//! MinikFS v3 streams fixed extents; v1/v2 retain their original bounded backend.
use crate::block;
use minik_abi::{
    DirectoryEntry, FileStat, Identity, StorageInfo, DISK_FULL, EXISTS, FILE_CAPACITY, FS_CORRUPT,
    FS_UNMOUNTED, FS_VERSION, INVALID, IS_DIR, MAX_PATH, NOT_DIR, NOT_FOUND, READ_ONLY, TOO_LARGE,
};

const NODES: usize = 32;
const RECORD: usize = 64;
const DATA: usize = 512 + NODES * RECORD;
const BYTES: usize = DATA + NODES * FILE_CAPACITY;
const SECTORS: u64 = (BYTES / 512) as u64;
const LARGE_CAPACITY: usize = 2 * 1024 * 1024;
const METADATA: usize = DATA + NODES * 16;
const LARGE_SECTORS: u64 = ((METADATA + NODES * LARGE_CAPACITY) / 512) as u64;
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
    &IMAGE[DATA + index * 16..DATA + (index + 1) * 16]
}
unsafe fn set_attributes(index: usize, identity: Identity, mode: u64) {
    let node = &mut IMAGE[DATA + index * 16..DATA + (index + 1) * 16];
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
    check()?;
    Ok(capacity_value())
}
fn capacity_value() -> usize {
    if unsafe { version() } == 3 {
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
    &IMAGE[512 + index * RECORD..512 + (index + 1) * RECORD]
}
unsafe fn record_mut(index: usize) -> &'static mut [u8] {
    &mut IMAGE[512 + index * RECORD..512 + (index + 1) * RECORD]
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
        if !matches!(version(), 1..=3) {
            return Err(FS_VERSION);
        }
        let large = version() == 3;
        let capacity = if large { LARGE_CAPACITY } else { FILE_CAPACITY };
        let end = if large { METADATA } else { BYTES };
        if get32(&IMAGE, 12) != 512
            || get32(&IMAGE, 16)
                != if large {
                    LARGE_SECTORS as u32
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
            if unused_seen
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
                || parent(index) >= index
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
            while current != 0 {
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

fn fail(error: i64) -> i64 {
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

async fn commit() -> Result<(), i64> {
    let (_, readonly) = block::info()?;
    if readonly {
        return Err(READ_ONLY);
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
            let bytes = if version() == 3 { METADATA } else { BYTES };
            for offset in (512..bytes).step_by(4096) {
                let end = (offset + 4096).min(bytes);
                block::write((offset / 512) as u64, &mut IMAGE[offset..end]).await?;
            }
            block::flush().await?;
            let sum = checksum(&IMAGE[512..bytes]);
            put64(&mut IMAGE, 32, generation);
            put64(&mut IMAGE, 40, sum);
            put32(&mut IMAGE, 28, 1);
            block::write(0, &mut IMAGE[..512]).await?;
            block::flush().await?;
        }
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
            let fresh = &IMAGE[..8] == b"MINIKNEW";
            let large = if fresh {
                sectors >= LARGE_SECTORS
            } else {
                version() == 3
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
                put32(&mut IMAGE, 8, if large { 3 } else { 2 });
                put32(&mut IMAGE, 12, 512);
                put32(
                    &mut IMAGE,
                    16,
                    if large {
                        LARGE_SECTORS as u32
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
    let (sectors, readonly) = block::info().unwrap_or((0, false));
    unsafe {
        StorageInfo {
            sectors,
            readonly: u64::from(readonly || MOUNTED && version() == 1),
            mounted: u64::from(MOUNTED),
            used_nodes: if MOUNTED {
                (0..NODES).filter(|&i| record(i)[0] != 0).count() as u64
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
    check()?;
    block::flush().await.map_err(fail)
}

pub async fn lookup(path: &str) -> Result<usize, i64> {
    let _lease = lease().await;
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
                    record(index)[0] != 0
                        && parent(index) == current
                        && name(index) == part.as_bytes()
                })
                .ok_or(NOT_FOUND)?;
        }
    }
    Ok(current)
}

pub async fn create(path: &str, directory: bool) -> Result<usize, i64> {
    let _lease = lease().await;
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
        let index = (1..NODES).find(|&i| record(i)[0] == 0).ok_or(DISK_FULL)?;
        let node = record_mut(index);
        node[0] = if directory { 2 } else { 1 };
        node[1] = filename.len() as u8;
        node[2..4].copy_from_slice(&(parent_index as u16).to_le_bytes());
        node[8..8 + filename.len()].copy_from_slice(filename.as_bytes());
        if version() == 3 && !directory {
            put64(record_mut(index), 56, checksum(&[]));
        }
        set_attributes(
            index,
            crate::process::identity(),
            if directory { 0o755 } else { 0o644 },
        );
        commit().await?;
        Ok(index)
    }
}

pub async fn read_dir(path: &str, ordinal: usize) -> Result<Option<DirectoryEntry>, i64> {
    let _lease = lease().await;
    let index = lookup(path).await?;
    unsafe {
        if record(index)[0] != 2 {
            return Err(NOT_DIR);
        }
        crate::access::check(&stat(index).await?, 5)?;
        Ok((1..NODES)
            .filter(|&i| record(i)[0] != 0 && parent(i) == index)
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
    let len = size(index).await?;
    let count = output.len().min(len.saturating_sub(offset));
    if count != 0 {
        if unsafe { version() } == 3 {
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
    if unsafe { version() } == 3 {
        begin_data().await?;
        let mut sum = unsafe { get64(record(index), 56) };
        let zeros = [0; 4096];
        for gap in (old_len..offset).step_by(zeros.len()) {
            let count = zeros.len().min(offset - gap);
            extent_write(index, gap, &zeros[..count]).await?;
            sum = extend_checksum(sum, &zeros[..count]);
        }
        extent_write(index, offset, &bytes[..length]).await?;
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
    check()?;
    if block::info()?.1 || unsafe { version() } == 1 {
        Err(READ_ONLY)
    } else {
        Ok(())
    }
}

pub async fn stat(index: usize) -> Result<FileStat, i64> {
    let _lease = lease().await;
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
    stat(index).await?;
    crate::access::mode(mode)?;
    writable().await?;
    unsafe { set_attributes(index, identity, mode) };
    commit().await
}
pub async fn write(index: usize, bytes: &[u8]) -> Result<(), i64> {
    let _lease = lease().await;
    size(index).await?;
    if bytes.len() > capacity().await? {
        return Err(TOO_LARGE);
    }
    writable().await?;
    if unsafe { version() } == 3 {
        begin_data().await?;
        extent_write(index, 0, bytes).await?;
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
    block::flush().await.map_err(fail)
}
