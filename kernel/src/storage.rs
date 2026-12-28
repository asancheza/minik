//! MinikFS v3 streams fixed extents; v1/v2 retain their original bounded backend.
use crate::block;
use minik_abi::{
    DirectoryEntry, FileStat, Identity, StorageInfo, DISK_FULL, EXISTS, FILE_CAPACITY, FS_CORRUPT,
    FS_UNMOUNTED, FS_VERSION, INVALID, IS_DIR, MAX_PATH, NOT_DIR, NOT_FOUND, READ_ONLY, TOO_LARGE,
    UNAVAILABLE,
};

const NODES: usize = 32;
const RECORD: usize = 64;
const DATA: usize = 512 + NODES * RECORD;
const BYTES: usize = DATA + NODES * FILE_CAPACITY;
const SECTORS: u64 = (BYTES / 512) as u64;
const LARGE_CAPACITY: usize = 2 * 1024 * 1024;
const METADATA: usize = DATA + NODES * 16;
const LARGE_SECTORS: u64 = ((METADATA + NODES * LARGE_CAPACITY) / 512) as u64;
const JOURNAL: u64 = LARGE_SECTORS;
const JOURNAL_META: u64 = JOURNAL + 1;
const JOURNAL_DATA: u64 = JOURNAL_META + (METADATA / 512) as u64;
const RECOVERY_SECTORS: u64 = JOURNAL_DATA + (LARGE_CAPACITY / 512) as u64;
const UNDO_MAGIC: &[u8; 8] = b"MINIKUND";
static mut REFS: [usize; NODES] = [0; NODES];
static mut DETACHED: [[u8; RECORD]; NODES] = [[0; RECORD]; NODES];
static mut DETACHED_ATTR: [[u8; 16]; NODES] = [[0; 16]; NODES];
static mut TRANSACTION: bool = false;
const MAGIC: &[u8; 8] = b"MINIKFS\0";
static mut IMAGE: [u8; BYTES] = [0; BYTES];
static mut MOUNTED: bool = false;
static mut ERROR: i64 = FS_UNMOUNTED;
static mut LOCK: crate::jobs::Mutex = crate::jobs::Mutex::NEW;
static mut SNAPSHOT: StorageInfo = StorageInfo {
    sectors: 0,
    mounted: 0,
    readonly: 0,
    used_nodes: 0,
    total_nodes: NODES as u64,
    file_capacity: FILE_CAPACITY as u64,
    generation: 0,
    error: FS_UNMOUNTED,
};

pub struct Lease(crate::jobs::Guard);

pub async fn lease() -> Lease {
    Lease(unsafe { crate::jobs::acquire(core::ptr::addr_of_mut!(LOCK)).await })
}

impl Drop for Lease {
    fn drop(&mut self) {
        if self.0.outermost() {
            unsafe { SNAPSHOT = snapshot() };
        }
    }
}

unsafe fn version() -> u32 {
    get32(&IMAGE, 8)
}
unsafe fn attributes(index: usize) -> &'static [u8] {
    if !linked(index) && REFS[index] != 0 {
        return &DETACHED_ATTR[index];
    }
    &IMAGE[DATA + index * 16..DATA + (index + 1) * 16]
}
unsafe fn set_attributes(index: usize, identity: Identity, mode: u64) {
    let node = if !linked(index) && REFS[index] != 0 {
        &mut DETACHED_ATTR[index][..]
    } else {
        &mut IMAGE[DATA + index * 16..DATA + (index + 1) * 16]
    };
    put32(node, 0, identity.uid);
    put32(node, 4, identity.gid);
    put32(node, 8, mode as u32);
}

fn get32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}
fn put32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}
fn get64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap())
}
fn put64(bytes: &mut [u8], offset: usize, value: u64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}
fn checksum(bytes: &[u8]) -> u64 {
    // Non-cryptographic corruption detection, not authentication.
    extend_checksum(0xcbf29ce484222325, bytes)
}
fn extend_checksum(sum: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(sum, |sum, byte| {
        (sum ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
    })
}
pub async fn capacity() -> Result<usize, i64> {
    let _lease = lease().await;
    if crate::storage5::active() {
        crate::storage5::check()?;
        return Ok(crate::storage5::capacity());
    }
    check()?;
    Ok(capacity_value())
}
fn capacity_value() -> usize {
    if crate::storage5::active() {
        return crate::storage5::capacity();
    }
    if unsafe { version() } >= 3 {
        LARGE_CAPACITY
    } else {
        FILE_CAPACITY
    }
}

async fn extent_read(index: usize, offset: usize, output: &mut [u8]) -> Result<(), i64> {
    let mut sector = [0; 512];
    let mut copied = 0;
    while copied < output.len() {
        let address = METADATA + index * LARGE_CAPACITY + offset + copied;
        if address % 512 == 0 && output.len() - copied >= 512 {
            let count = ((output.len() - copied).min(4096) / 512) * 512;
            block::read((address / 512) as u64, &mut output[copied..copied + count])
                .await
                .map_err(fail)?;
            copied += count;
        } else {
            block::read((address / 512) as u64, &mut sector)
                .await
                .map_err(fail)?;
            let start = address % 512;
            let count = (512 - start).min(output.len() - copied);
            output[copied..copied + count].copy_from_slice(&sector[start..start + count]);
            copied += count;
        }
    }
    Ok(())
}

async fn extent_write(index: usize, offset: usize, bytes: &[u8]) -> Result<(), i64> {
    let mut sector = [0; 512];
    let mut copied = 0;
    while copied < bytes.len() {
        let address = METADATA + index * LARGE_CAPACITY + offset + copied;
        let start = address % 512;
        let count = (512 - start).min(bytes.len() - copied);
        if start != 0 || count != 512 {
            block::read((address / 512) as u64, &mut sector)
                .await
                .map_err(fail)?;
        }
        sector[start..start + count].copy_from_slice(&bytes[copied..copied + count]);
        block::write((address / 512) as u64, &mut sector)
            .await
            .map_err(fail)?;
        crash_phase("main-data-write").await;
        copied += count;
    }
    Ok(())
}

async fn extent_checksum(index: usize, length: usize) -> Result<u64, i64> {
    let mut bytes = [0; 4096];
    let mut sum = checksum(&[]);
    for offset in (0..length).step_by(bytes.len()) {
        let count = bytes.len().min(length - offset);
        extent_read(index, offset, &mut bytes[..count]).await?;
        sum = extend_checksum(sum, &bytes[..count]);
    }
    Ok(sum)
}
unsafe fn record(index: usize) -> &'static [u8] {
    if !linked(index) && REFS[index] != 0 {
        return &DETACHED[index];
    }
    &IMAGE[512 + index * RECORD..512 + (index + 1) * RECORD]
}
unsafe fn record_mut(index: usize) -> &'static mut [u8] {
    if !linked(index) && REFS[index] != 0 {
        return &mut DETACHED[index];
    }
    &mut IMAGE[512 + index * RECORD..512 + (index + 1) * RECORD]
}
unsafe fn linked(index: usize) -> bool {
    IMAGE[512 + index * RECORD] != 0
}

pub fn retain(index: usize) {
    if crate::storage5::active() {
        return crate::storage5::retain(index);
    }
    unsafe {
        assert!(index < NODES && record(index)[0] != 0);
        REFS[index] += 1;
    }
}

pub fn release(index: usize) {
    if crate::storage5::active() {
        return crate::storage5::release(index);
    }
    unsafe {
        assert!(REFS[index] != 0);
        REFS[index] -= 1;
        if REFS[index] == 0 {
            DETACHED[index].fill(0);
            DETACHED_ATTR[index].fill(0);
        }
    }
}

unsafe fn detach(index: usize) {
    if REFS[index] != 0 {
        DETACHED[index].copy_from_slice(record(index));
        DETACHED_ATTR[index].copy_from_slice(attributes(index));
    }
    IMAGE[512 + index * RECORD..512 + (index + 1) * RECORD].fill(0);
    IMAGE[DATA + index * 16..DATA + (index + 1) * 16].fill(0);
}
unsafe fn parent(index: usize) -> usize {
    u16::from_le_bytes(record(index)[2..4].try_into().unwrap()) as usize
}
unsafe fn name(index: usize) -> &'static [u8] {
    let node = record(index);
    &node[8..8 + node[1] as usize]
}

async fn validate_image() -> Result<(), i64> {
    unsafe {
        if &IMAGE[..8] != MAGIC {
            return Err(FS_CORRUPT);
        }
        if !matches!(version(), 1..=4) {
            return Err(FS_VERSION);
        }
        let large = version() >= 3;
        let capacity = if large { LARGE_CAPACITY } else { FILE_CAPACITY };
        let end = if large { METADATA } else { BYTES };
        if get32(&IMAGE, 12) != 512
            || get32(&IMAGE, 16)
                != if large {
                    (if version() == 4 {
                        RECOVERY_SECTORS
                    } else {
                        LARGE_SECTORS
                    }) as u32
                } else {
                    SECTORS as u32
                }
            || get32(&IMAGE, 20) != NODES as u32
            || get32(&IMAGE, 24) != capacity as u32
            || get32(&IMAGE, 28) != 1
            || get64(&IMAGE, 32) == 0
            || get64(&IMAGE, 32) == u64::MAX
            || IMAGE[48..512].iter().any(|&b| b != 0)
            || get64(&IMAGE, 40) != checksum(&IMAGE[512..end])
        {
            return Err(FS_CORRUPT);
        }
        let mut unused_seen = false;
        for index in 0..NODES {
            let node = record(index);
            let data = if large {
                &[][..]
            } else {
                &IMAGE[DATA + index * FILE_CAPACITY..DATA + (index + 1) * FILE_CAPACITY]
            };
            if node[0] == 0 {
                unused_seen = true;
                if index == 0 || node.iter().chain(data).any(|&b| b != 0) {
                    return Err(FS_CORRUPT);
                }
                continue;
            }
            if (unused_seen && version() != 4)
                || node[0] != 1 && node[0] != 2
                || node[1] >= 48
                || get32(node, 4) as usize > capacity
                || node[8 + node[1] as usize..if large { 56 } else { RECORD }]
                    .iter()
                    .any(|&b| b != 0)
            {
                return Err(FS_CORRUPT);
            }
            let length = get32(node, 4) as usize;
            let tail = if index == 0 && version() == 2 {
                NODES * 16
            } else {
                length
            };
            if !large && data[tail..].iter().any(|&b| b != 0) || node[0] == 2 && length != 0 {
                return Err(FS_CORRUPT);
            }
            if large
                && (if node[0] == 1 {
                    get64(node, 56) != extent_checksum(index, length).await?
                } else {
                    get64(node, 56) != 0
                })
            {
                return Err(FS_CORRUPT);
            }
            if version() >= 2 {
                let metadata = attributes(index);
                if get32(metadata, 8) & !0o777 != 0 || get32(metadata, 12) != 0 {
                    return Err(FS_CORRUPT);
                }
            }
            if index == 0 {
                if node[0] != 2 || node[1] != 0 || parent(0) != 0 {
                    return Err(FS_CORRUPT);
                }
                if version() >= 2 {
                    for index in 0..NODES {
                        if record(index)[0] == 0 && attributes(index).iter().any(|&b| b != 0) {
                            return Err(FS_CORRUPT);
                        }
                    }
                }
                continue;
            }
            let filename = core::str::from_utf8(name(index)).map_err(|_| FS_CORRUPT)?;
            if filename.is_empty()
                || filename == "."
                || filename == ".."
                || filename.as_bytes().iter().any(|&b| b == 0 || b == b'/')
                || parent(index) >= NODES
                || (version() != 4 && parent(index) >= index)
                || record(parent(index))[0] != 2
            {
                return Err(FS_CORRUPT);
            }
            for other in 1..index {
                if record(other)[0] != 0
                    && parent(other) == parent(index)
                    && name(other) == name(index)
                {
                    return Err(FS_CORRUPT);
                }
            }
            let mut path_len = 5; // "/data"
            let mut current = index;
            let mut hops = 0;
            while current != 0 {
                hops += 1;
                if current >= NODES || hops >= NODES {
                    return Err(FS_CORRUPT);
                }
                if record(current)[0] == 0 || record(current)[1] >= 48 {
                    return Err(FS_CORRUPT);
                }
                path_len += 1 + name(current).len();
                current = parent(current);
            }
            if path_len > MAX_PATH {
                return Err(FS_CORRUPT);
            }
        }
    }
    Ok(())
}

fn check() -> Result<(), i64> {
    unsafe {
        if MOUNTED {
            Ok(())
        } else {
            Err(ERROR)
        }
    }
}

pub(crate) fn fail(error: i64) -> i64 {
    block::invalidate();
    unsafe {
        MOUNTED = false;
        ERROR = error;
    }
    crate::log!(
        "minikfs: /data unavailable (error {}); no persistence acknowledged\n",
        error
    );
    error
}

pub(crate) async fn crash_phase(phase: &str) {
    if option_env!("MINIK_FS_CRASH_PHASE") == Some(phase) {
        crate::log!("minikfs: crash checkpoint {}\n", phase);
        loop {
            crate::jobs::cooperate().await;
        }
    }
}

async fn begin_transaction(extent: Option<(usize, usize, usize)>) -> Result<(), i64> {
    if unsafe { version() } != 4 {
        return Ok(());
    }
    assert!(!unsafe { TRANSACTION });
    let result = async {
        let mut header = [0; 512];
        let mut buffer = [0; 4096];
        let mut sum = checksum(&[]);
        // Read the durable before-image, not the already edited in-memory metadata.
        for sector in (0..METADATA / 512).step_by(8) {
            let count = (METADATA - sector * 512).min(buffer.len());
            block::read(sector as u64, &mut buffer[..count]).await?;
            block::write(JOURNAL_META + sector as u64, &mut buffer[..count]).await?;
            crash_phase("undo-metadata-write").await;
            sum = extend_checksum(sum, &buffer[..count]);
        }
        crash_phase("undo-metadata").await;
        if let Some((index, start, length)) = extent {
            put32(&mut header, 8, index as u32 + 1);
            put32(&mut header, 12, start as u32);
            put32(&mut header, 16, length as u32);
            for offset in (0..length).step_by(buffer.len()) {
                let count = (length - offset).min(buffer.len());
                extent_read(index, start + offset, &mut buffer[..count]).await?;
                block::write(JOURNAL_DATA + (offset / 512) as u64, &mut buffer[..count]).await?;
                crash_phase("undo-data-write").await;
                sum = extend_checksum(sum, &buffer[..count]);
            }
        }
        crash_phase("undo-data").await;
        block::flush().await?;
        crash_phase("undo-flushed").await;
        header[..8].copy_from_slice(UNDO_MAGIC);
        put64(&mut header, 24, sum);
        let sum = checksum(&header[..32]);
        put64(&mut header, 32, sum);
        block::write(JOURNAL, &mut header).await?;
        block::flush().await?;
        unsafe { TRANSACTION = true };
        crash_phase("undo-published").await;
        Ok(())
    }
    .await;
    result.map_err(fail)
}

async fn finish_transaction() -> Result<(), i64> {
    if unsafe { version() } == 4 {
        assert!(unsafe { TRANSACTION });
        let mut zero = [0; 512];
        block::write(JOURNAL, &mut zero).await.map_err(fail)?;
        crash_phase("undo-cleared").await;
        block::flush().await.map_err(fail)?;
        unsafe { TRANSACTION = false };
    }
    Ok(())
}

async fn recover() -> Result<(), i64> {
    let mut header = [0; 512];
    block::read(JOURNAL, &mut header).await?;
    if header.iter().all(|&b| b == 0) {
        return Ok(());
    }
    if block::info()?.1 {
        return Err(READ_ONLY);
    }
    let index = get32(&header, 8) as usize;
    let start = get32(&header, 12) as usize;
    let length = get32(&header, 16) as usize;
    if &header[..8] != UNDO_MAGIC
        || get64(&header, 32) != checksum(&header[..32])
        || header[20..24]
            .iter()
            .chain(header[40..].iter())
            .any(|&b| b != 0)
        || index > NODES
        || start % 512 != 0
        || length % 512 != 0
        || start
            .checked_add(length)
            .is_none_or(|end| end > LARGE_CAPACITY)
        || (index == 0 && (start != 0 || length != 0))
    {
        return Err(FS_CORRUPT);
    }
    let mut buffer = [0; 4096];
    let mut sum = checksum(&[]);
    // Verify all undo bytes before modifying the main volume.
    for sector in (0..METADATA / 512).step_by(8) {
        let count = (METADATA - sector * 512).min(buffer.len());
        block::read(JOURNAL_META + sector as u64, &mut buffer[..count]).await?;
        sum = extend_checksum(sum, &buffer[..count]);
    }
    for offset in (0..length).step_by(buffer.len()) {
        let count = (length - offset).min(buffer.len());
        block::read(JOURNAL_DATA + (offset / 512) as u64, &mut buffer[..count]).await?;
        sum = extend_checksum(sum, &buffer[..count]);
    }
    if sum != get64(&header, 24) {
        return Err(FS_CORRUPT);
    }
    for offset in (0..length).step_by(buffer.len()) {
        let count = (length - offset).min(buffer.len());
        block::read(JOURNAL_DATA + (offset / 512) as u64, &mut buffer[..count]).await?;
        extent_write(index - 1, start + offset, &buffer[..count]).await?;
        crash_phase("recovery-data-write").await;
    }
    crash_phase("recovery-data").await;
    for sector in 1..METADATA / 512 {
        block::read(JOURNAL_META + sector as u64, &mut buffer[..512]).await?;
        block::write(sector as u64, &mut buffer[..512]).await?;
        crash_phase("recovery-metadata-write").await;
    }
    block::flush().await?;
    crash_phase("recovery-metadata").await;
    block::read(JOURNAL_META, &mut buffer[..512]).await?;
    block::write(0, &mut buffer[..512]).await?;
    block::flush().await?;
    crash_phase("recovery-header").await;
    header.fill(0);
    block::write(JOURNAL, &mut header).await?;
    block::flush().await?;
    crate::log!("minikfs: recovered interrupted transaction\n");
    Ok(())
}

async fn commit() -> Result<(), i64> {
    let (_, readonly) = block::info()?;
    if readonly {
        return Err(READ_ONLY);
    }
    if unsafe { version() } == 4 && !unsafe { TRANSACTION } {
        begin_transaction(None).await?;
    }
    let result = async {
        unsafe {
            let generation = get64(&IMAGE, 32)
                .checked_add(1)
                .filter(|&value| value < u64::MAX)
                .ok_or(FS_CORRUPT)?;
            put32(&mut IMAGE, 28, 0);
            block::write(0, &mut IMAGE[..512]).await?;
            block::flush().await?;
            crash_phase("main-dirty").await;
            let bytes = if version() >= 3 { METADATA } else { BYTES };
            for offset in (512..bytes).step_by(4096) {
                let end = (offset + 4096).min(bytes);
                block::write((offset / 512) as u64, &mut IMAGE[offset..end]).await?;
                crash_phase("main-metadata-write").await;
            }
            block::flush().await?;
            crash_phase("main-metadata-flushed").await;
            let sum = checksum(&IMAGE[512..bytes]);
            put64(&mut IMAGE, 32, generation);
            put64(&mut IMAGE, 40, sum);
            put32(&mut IMAGE, 28, 1);
            block::write(0, &mut IMAGE[..512]).await?;
            crash_phase("main-clean-write").await;
            block::flush().await?;
            crash_phase("main-clean-flushed").await;
        }
        finish_transaction().await?;
        Ok(())
    }
    .await;
    result.map_err(fail)
}

pub async fn init() {
    let _lease = lease().await;
    let result = async {
        block::init()?;
        let (sectors, readonly) = block::info()?;
        if sectors < SECTORS {
            return Err(FS_CORRUPT);
        }
        unsafe {
            block::read(0, &mut IMAGE[..512]).await?;
            if &IMAGE[..8] == MAGIC && version() == 5 {
                crate::storage5::init(sectors, readonly)
                    .await
                    .map_err(crate::storage5::fail)?;
                MOUNTED = true;
                ERROR = 0;
                return Ok(());
            }
            if &IMAGE[..8] == MAGIC && !matches!(version(), 1..=4) {
                return Err(FS_VERSION);
            }
            let recovery = version() == 4 || &IMAGE[..8] == b"MINIKN04";
            if recovery {
                if sectors < RECOVERY_SECTORS {
                    return Err(FS_CORRUPT);
                }
                recover().await?;
                block::read(0, &mut IMAGE[..512]).await?;
            }
            let fresh = &IMAGE[..8] == b"MINIKNEW" || &IMAGE[..8] == b"MINIKN04";
            let large = if fresh {
                sectors >= LARGE_SECTORS
            } else {
                version() >= 3
            };
            if large && sectors < LARGE_SECTORS {
                return Err(FS_CORRUPT);
            }
            let bytes = if large { METADATA } else { BYTES };
            for offset in (512..bytes).step_by(4096) {
                let end = (offset + 4096).min(bytes);
                block::read((offset / 512) as u64, &mut IMAGE[offset..end]).await?;
            }
            if fresh {
                if IMAGE[8..bytes].iter().any(|&b| b != 0) {
                    return Err(FS_CORRUPT);
                }
                if large {
                    let mut buffer = [0; 4096];
                    for sector in (METADATA as u64 / 512..LARGE_SECTORS).step_by(8) {
                        block::read(sector, &mut buffer).await?;
                        if buffer.iter().any(|&b| b != 0) {
                            return Err(FS_CORRUPT);
                        }
                    }
                }
                if readonly {
                    return Err(READ_ONLY);
                }
                IMAGE[..8].copy_from_slice(MAGIC);
                put32(&mut IMAGE, 8, if recovery { 4 } else if large { 3 } else { 2 });
                put32(&mut IMAGE, 12, 512);
                put32(
                    &mut IMAGE,
                    16,
                    if large {
                        (if recovery { RECOVERY_SECTORS } else { LARGE_SECTORS }) as u32
                    } else {
                        SECTORS as u32
                    },
                );
                put32(&mut IMAGE, 20, NODES as u32);
                put32(
                    &mut IMAGE,
                    24,
                    if large {
                        LARGE_CAPACITY as u32
                    } else {
                        FILE_CAPACITY as u32
                    },
                );
                record_mut(0)[0] = 2;
                set_attributes(0, crate::access::ROOT, 0o755);
                commit().await?;
                crate::log!("minikfs: explicitly provisioned new image\n");
            }
            validate_image().await?;
            if version() == 1 {
                crate::log!("minikfs: legacy v1 is read-only; stop guest and use tools/upgrade-image.py SOURCE NEW_OUTPUT (source retained)\n");
            }
            MOUNTED = true;
            ERROR = 0;
        }
        crate::log!(
            "minikfs: /data mounted (v{}, 32 nodes, {} bytes/file, {})\n",
            unsafe { version() },
            capacity_value(),
            if readonly || unsafe { version() } == 1 {
                "read-only"
            } else {
                "synchronous"
            }
        );
        Ok(())
    }.await;
    if let Err(error) = result {
        fail(error);
    }
}

pub fn info() -> StorageInfo {
    unsafe { SNAPSHOT }
}

fn snapshot() -> StorageInfo {
    if crate::storage5::active() {
        return crate::storage5::info();
    }
    let (sectors, readonly) = block::info().unwrap_or((0, false));
    unsafe {
        StorageInfo {
            sectors,
            readonly: u64::from(readonly || MOUNTED && version() == 1),
            mounted: u64::from(MOUNTED),
            used_nodes: if MOUNTED {
                (0..NODES).filter(|&i| linked(i)).count() as u64
            } else {
                0
            },
            total_nodes: NODES as u64,
            file_capacity: capacity_value() as u64,
            generation: if MOUNTED { get64(&IMAGE, 32) } else { 0 },
            error: ERROR,
        }
    }
}

pub async fn flush() -> Result<(), i64> {
    let _lease = lease().await;
    if crate::storage5::active() {
        crate::storage5::check()?;
        return block::flush().await.map_err(crate::storage5::fail);
    }
    check()?;
    block::flush().await.map_err(fail)
}

pub async fn lookup(path: &str) -> Result<usize, i64> {
    let _lease = lease().await;
    if crate::storage5::active() {
        return crate::storage5::lookup(path).await;
    }
    check()?;
    let relative = path.strip_prefix("/data").ok_or(INVALID)?;
    if !relative.is_empty() && !relative.starts_with('/') {
        return Err(INVALID);
    }
    let mut current = 0;
    for part in relative.split('/').filter(|p| !p.is_empty()) {
        unsafe {
            if record(current)[0] != 2 {
                return Err(NOT_DIR);
            }
            crate::access::check(&stat(current).await?, 1)?;
            current = (1..NODES)
                .find(|&index| {
                    linked(index) && parent(index) == current && name(index) == part.as_bytes()
                })
                .ok_or(NOT_FOUND)?;
        }
    }
    Ok(current)
}

pub async fn node_path(index: usize, output: &mut [u8; MAX_PATH]) -> Result<usize, i64> {
    let _lease = lease().await;
    if crate::storage5::active() {
        return crate::storage5::node_path(index, output).await;
    }
    check()?;
    let mut start = MAX_PATH;
    let mut current = index;
    unsafe {
        for _ in 0..NODES {
            if current >= NODES || !linked(current) {
                return Err(NOT_FOUND);
            }
            if current == 0 {
                start = start.checked_sub(5).ok_or(TOO_LARGE)?;
                output[start..start + 5].copy_from_slice(b"/data");
                let len = MAX_PATH - start;
                output.copy_within(start.., 0);
                return Ok(len);
            }
            let name = name(current);
            start = start.checked_sub(name.len() + 1).ok_or(TOO_LARGE)?;
            output[start] = b'/';
            output[start + 1..start + 1 + name.len()].copy_from_slice(name);
            current = parent(current);
        }
    }
    Err(FS_CORRUPT)
}

async fn removable(index: usize) -> Result<(), i64> {
    use minik_abi::{BUSY, NOT_EMPTY};
    unsafe {
        if index == 0 {
            return Err(BUSY);
        }
        if record(index)[0] == 2 {
            if (1..NODES).any(|i| linked(i) && parent(i) == index) {
                return Err(NOT_EMPTY);
            }
            if REFS[index] != 0 {
                return Err(BUSY);
            }
        }
    }
    Ok(())
}

pub async fn unlink(path: &str) -> Result<(), i64> {
    let _lease = lease().await;
    if crate::storage5::active() {
        return crate::storage5::unlink(path).await;
    }
    let index = lookup(path).await?;
    writable().await?;
    if unsafe { version() } != 4 {
        return Err(FS_VERSION);
    }
    crate::access::check(&stat(unsafe { parent(index) }).await?, 3)?;
    removable(index).await?;
    begin_transaction(None).await?;
    unsafe { detach(index) };
    commit().await
}

pub async fn rename(old: &str, new: &str) -> Result<(), i64> {
    rename_impl(old, new, false).await
}

pub async fn rename_no_replace(old: &str, new: &str) -> Result<(), i64> {
    rename_impl(old, new, true).await
}

async fn rename_impl(old: &str, new: &str, no_replace: bool) -> Result<(), i64> {
    let _lease = lease().await;
    if crate::storage5::active() {
        if no_replace {
            return Err(FS_VERSION);
        }
        return crate::storage5::rename(old, new).await;
    }
    let source = lookup(old).await?;
    writable().await?;
    if unsafe { version() } != 4 {
        return Err(FS_VERSION);
    }
    let (parent_path, filename) = new.rsplit_once('/').ok_or(INVALID)?;
    let parent_index = lookup(parent_path).await?;
    if stat(parent_index).await?.kind != 1 {
        return Err(NOT_DIR);
    }
    crate::access::check(&stat(unsafe { parent(source) }).await?, 3)?;
    crate::access::check(&stat(parent_index).await?, 3)?;
    let target = match lookup(new).await {
        Ok(index) => Some(index),
        Err(NOT_FOUND) => None,
        Err(error) => return Err(error),
    };
    if no_replace && target.is_some() {
        return Err(EXISTS);
    }
    if target == Some(source) {
        return Ok(());
    }
    unsafe {
        let mut ancestor = parent_index;
        loop {
            if ancestor == source {
                return Err(INVALID);
            }
            if ancestor == 0 {
                break;
            }
            ancestor = parent(ancestor);
        }
        for index in 1..NODES {
            if !linked(index) {
                continue;
            }
            let mut current = index;
            let mut suffix = 0;
            while current != 0 && current != source {
                suffix += name(current).len() + 1;
                current = parent(current);
            }
            if current == source && new.len() + suffix > MAX_PATH {
                return Err(TOO_LARGE);
            }
        }
        if let Some(target) = target {
            if record(source)[0] != record(target)[0] {
                return Err(if record(target)[0] == 2 {
                    IS_DIR
                } else {
                    NOT_DIR
                });
            }
            removable(target).await?;
        }
    }
    begin_transaction(None).await?;
    unsafe {
        if let Some(target) = target {
            detach(target);
        }
        let node = record_mut(source);
        node[1] = filename.len() as u8;
        node[2..4].copy_from_slice(&(parent_index as u16).to_le_bytes());
        node[8..56].fill(0);
        node[8..8 + filename.len()].copy_from_slice(filename.as_bytes());
    }
    commit().await
}

pub async fn mode_supported() -> Result<(), i64> {
    let _lease = lease().await;
    if crate::storage5::active() {
        return Ok(());
    }
    check()?;
    if unsafe { version() } < 2 {
        Err(FS_VERSION)
    } else {
        Ok(())
    }
}

pub async fn create_mode(path: &str, directory: bool, mode: Option<u64>) -> Result<usize, i64> {
    let _lease = lease().await;
    if let Some(mode) = mode {
        crate::access::mode(mode)?;
        mode_supported().await?;
    }
    if crate::storage5::active() {
        return crate::storage5::create_mode(path, directory, mode).await;
    }
    match lookup(path).await {
        Ok(_) => return Err(EXISTS),
        Err(NOT_FOUND) => {}
        Err(error) => return Err(error),
    }
    writable().await?;
    let (path, filename) = path.rsplit_once('/').ok_or(INVALID)?;
    let parent_index = lookup(path).await?;
    unsafe {
        if record(parent_index)[0] != 2 {
            return Err(NOT_DIR);
        }
        crate::access::check(&stat(parent_index).await?, 3)?;
        let index = (1..NODES)
            .find(|&i| !linked(i) && REFS[i] == 0)
            .ok_or(DISK_FULL)?;
        let node = record_mut(index);
        node[0] = if directory { 2 } else { 1 };
        node[1] = filename.len() as u8;
        node[2..4].copy_from_slice(&(parent_index as u16).to_le_bytes());
        node[8..8 + filename.len()].copy_from_slice(filename.as_bytes());
        if version() >= 3 && !directory {
            put64(record_mut(index), 56, checksum(&[]));
        }
        set_attributes(
            index,
            crate::process::identity(),
            mode.unwrap_or(if directory { 0o755 } else { 0o644 }),
        );
        commit().await?;
        Ok(index)
    }
}

pub async fn read_dir(path: &str, ordinal: usize) -> Result<Option<DirectoryEntry>, i64> {
    let _lease = lease().await;
    if crate::storage5::active() {
        return crate::storage5::read_dir(path, ordinal).await;
    }
    let index = lookup(path).await?;
    unsafe {
        if record(index)[0] != 2 {
            return Err(NOT_DIR);
        }
        crate::access::check(&stat(index).await?, 5)?;
        Ok((1..NODES)
            .filter(|&i| linked(i) && parent(i) == index)
            .nth(ordinal)
            .map(|i| {
                let mut entry = DirectoryEntry::EMPTY;
                entry.name[..name(i).len()].copy_from_slice(name(i));
                entry.kind = u64::from(record(i)[0] == 2);
                entry.size = get32(record(i), 4) as u64;
                entry
            }))
    }
}

pub async fn size(index: usize) -> Result<usize, i64> {
    let _lease = lease().await;
    if crate::storage5::active() {
        return crate::storage5::size(index).await;
    }
    check()?;
    unsafe {
        if index >= NODES || record(index)[0] == 0 {
            return Err(NOT_FOUND);
        }
        if record(index)[0] == 2 {
            return Err(IS_DIR);
        }
        Ok(get32(record(index), 4) as usize)
    }
}

pub async fn read_at(index: usize, offset: usize, output: &mut [u8]) -> Result<usize, i64> {
    let _lease = lease().await;
    if crate::storage5::active() {
        return crate::storage5::read_at(index, offset, output).await;
    }
    let len = size(index).await?;
    let count = output.len().min(len.saturating_sub(offset));
    if count != 0 {
        if unsafe { version() } >= 3 {
            extent_read(index, offset, &mut output[..count]).await?;
            return Ok(count);
        }
        unsafe {
            output[..count]
                .copy_from_slice(&IMAGE[DATA + index * FILE_CAPACITY + offset..][..count]);
        }
    }
    Ok(count)
}

pub async fn write_at(index: usize, offset: usize, bytes: &[u8]) -> Result<usize, i64> {
    let _lease = lease().await;
    if crate::storage5::active() {
        return crate::storage5::write_at(index, offset, bytes).await;
    }
    let old_len = size(index).await?;
    writable().await?;
    if bytes.is_empty() {
        return Ok(0);
    }
    let capacity = capacity().await?;
    if offset >= capacity {
        return Err(TOO_LARGE);
    }
    let length = bytes.len().min(capacity - offset);
    let end = offset + length;
    if unsafe { version() } >= 3 {
        let start = old_len.min(offset) / 512 * 512;
        let backup_end = end.div_ceil(512) * 512;
        begin_transaction(Some((index, start, backup_end - start))).await?;
        begin_data().await?;
        let mut sum = unsafe { get64(record(index), 56) };
        let zeros = [0; 4096];
        for gap in (old_len..offset).step_by(zeros.len()) {
            let count = zeros.len().min(offset - gap);
            extent_write(index, gap, &zeros[..count]).await?;
            sum = extend_checksum(sum, &zeros[..count]);
        }
        extent_write(index, offset, &bytes[..length]).await?;
        crash_phase("main-data").await;
        sum = if offset >= old_len {
            extend_checksum(sum, &bytes[..length])
        } else {
            extent_checksum(index, old_len.max(end)).await?
        };
        unsafe {
            put32(record_mut(index), 4, old_len.max(end) as u32);
            put64(record_mut(index), 56, sum);
        }
        commit().await?;
        return Ok(length);
    }
    unsafe {
        IMAGE[DATA + index * FILE_CAPACITY + offset..][..length].copy_from_slice(&bytes[..length]);
        put32(record_mut(index), 4, old_len.max(end) as u32);
    }
    commit().await?;
    Ok(length)
}

pub async fn writable() -> Result<(), i64> {
    let _lease = lease().await;
    if crate::storage5::active() {
        return crate::storage5::writable().await;
    }
    check()?;
    if block::info()?.1 || unsafe { version() } == 1 {
        Err(READ_ONLY)
    } else {
        Ok(())
    }
}

pub async fn truncate(index: usize, length: usize) -> Result<(), i64> {
    let _lease = lease().await;
    if crate::storage5::active() {
        return crate::storage5::truncate(index, length).await;
    }
    let old_length = size(index).await?;
    writable().await?;
    // The additive resize contract requires the existing durable undo journal.
    if unsafe { version() } != 4 {
        return Err(UNAVAILABLE);
    }
    if length > capacity().await? {
        return Err(TOO_LARGE);
    }
    if length == old_length {
        return Ok(());
    }
    let sum = if length < old_length {
        extent_checksum(index, length).await?
    } else {
        unsafe { get64(record(index), 56) }
    };
    if length > old_length {
        let start = old_length / 512 * 512;
        let end = length.div_ceil(512) * 512;
        begin_transaction(Some((index, start, end - start))).await?;
        begin_data().await?;
        let zeros = [0; 4096];
        let mut sum = sum;
        for offset in (old_length..length).step_by(zeros.len()) {
            let count = zeros.len().min(length - offset);
            extent_write(index, offset, &zeros[..count]).await?;
            sum = extend_checksum(sum, &zeros[..count]);
        }
        crash_phase("main-data").await;
        unsafe {
            put32(record_mut(index), 4, length as u32);
            put64(record_mut(index), 56, sum);
        }
    } else {
        begin_transaction(None).await?;
        unsafe {
            put32(record_mut(index), 4, length as u32);
            put64(record_mut(index), 56, sum);
        }
    }
    commit().await
}

pub async fn stat(index: usize) -> Result<FileStat, i64> {
    let _lease = lease().await;
    if crate::storage5::active() {
        return crate::storage5::stat(index).await;
    }
    check()?;
    unsafe {
        if index >= NODES || record(index)[0] == 0 {
            return Err(NOT_FOUND);
        }
        let directory = record(index)[0] == 2;
        let (uid, gid, mode) = if version() == 1 {
            (0, 0, if directory { 0o755 } else { 0o644 })
        } else {
            let a = attributes(index);
            (get32(a, 0), get32(a, 4), get32(a, 8))
        };
        Ok(FileStat {
            node: 64 + index as u64,
            size: get32(record(index), 4) as u64,
            kind: u64::from(directory),
            uid,
            gid,
            mode: u64::from(mode),
        })
    }
}

pub async fn metadata(index: usize, identity: Identity, mode: u64) -> Result<(), i64> {
    let _lease = lease().await;
    if crate::storage5::active() {
        return crate::storage5::metadata(index, identity, mode).await;
    }
    stat(index).await?;
    crate::access::mode(mode)?;
    writable().await?;
    unsafe { set_attributes(index, identity, mode) };
    commit().await
}
pub async fn write(index: usize, bytes: &[u8]) -> Result<(), i64> {
    let _lease = lease().await;
    if crate::storage5::active() {
        return crate::storage5::write(index, bytes).await;
    }
    size(index).await?;
    if bytes.len() > capacity().await? {
        return Err(TOO_LARGE);
    }
    writable().await?;
    if unsafe { version() } >= 3 {
        begin_transaction(Some((index, 0, bytes.len().div_ceil(512) * 512))).await?;
        begin_data().await?;
        extent_write(index, 0, bytes).await?;
        crash_phase("main-data").await;
        unsafe {
            put32(record_mut(index), 4, bytes.len() as u32);
            put64(record_mut(index), 56, checksum(bytes));
        }
        return commit().await;
    }
    unsafe {
        let data = &mut IMAGE[DATA + index * FILE_CAPACITY..DATA + (index + 1) * FILE_CAPACITY];
        data.fill(0);
        data[..bytes.len()].copy_from_slice(bytes);
        put32(record_mut(index), 4, bytes.len() as u32);
    }

    commit().await
}

async fn begin_data() -> Result<(), i64> {
    unsafe {
        if get64(&IMAGE, 32) >= u64::MAX - 1 {
            return Err(fail(FS_CORRUPT));
        }
        put32(&mut IMAGE, 28, 0);
        block::write(0, &mut IMAGE[..512]).await.map_err(fail)?;
    }
    block::flush().await.map_err(fail)?;
    crash_phase("data-dirty").await;
    Ok(())
}
