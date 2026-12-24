//! MinikFS v2: ownership table in the root's unused extent; v1 mounts read-only.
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
const MAGIC: &[u8; 8] = b"MINIKFS\0";
static mut IMAGE: [u8; BYTES] = [0; BYTES];
static mut MOUNTED: bool = false;
static mut ERROR: i64 = FS_UNMOUNTED;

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
    bytes.iter().fold(0xcbf29ce484222325u64, |sum, byte| {
        (sum ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
    })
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

fn validate_image() -> Result<(), i64> {
    unsafe {
        if &IMAGE[..8] != MAGIC {
            return Err(FS_CORRUPT);
        }
        if !matches!(version(), 1 | 2) {
            return Err(FS_VERSION);
        }
        if get32(&IMAGE, 12) != 512
            || get32(&IMAGE, 16) != SECTORS as u32
            || get32(&IMAGE, 20) != NODES as u32
            || get32(&IMAGE, 24) != FILE_CAPACITY as u32
            || get32(&IMAGE, 28) != 1
            || get64(&IMAGE, 32) == 0
            || IMAGE[48..512].iter().any(|&b| b != 0)
            || get64(&IMAGE, 40) != checksum(&IMAGE[512..])
        {
            return Err(FS_CORRUPT);
        }
        let mut unused_seen = false;
        for index in 0..NODES {
            let node = record(index);
            let data = &IMAGE[DATA + index * FILE_CAPACITY..DATA + (index + 1) * FILE_CAPACITY];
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
                || get32(node, 4) as usize > FILE_CAPACITY
                || node[8 + node[1] as usize..].iter().any(|&b| b != 0)
            {
                return Err(FS_CORRUPT);
            }
            let length = get32(node, 4) as usize;
            let tail = if index == 0 && version() == 2 {
                NODES * 16
            } else {
                length
            };
            if data[tail..].iter().any(|&b| b != 0) || node[0] == 2 && length != 0 {
                return Err(FS_CORRUPT);
            }
            if version() == 2 {
                let metadata = attributes(index);
                if get32(metadata, 8) & !0o777 != 0 || get32(metadata, 12) != 0 {
                    return Err(FS_CORRUPT);
                }
            }
            if index == 0 {
                if node[0] != 2 || node[1] != 0 || parent(0) != 0 {
                    return Err(FS_CORRUPT);
                }
                if version() == 2 {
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

fn commit() -> Result<(), i64> {
    let (_, readonly) = block::info()?;
    if readonly {
        return Err(READ_ONLY);
    }
    let result = (|| {
        unsafe {
            let generation = get64(&IMAGE, 32).checked_add(1).ok_or(FS_CORRUPT)?;
            put32(&mut IMAGE, 28, 0);
            block::write(0, &mut IMAGE[..512])?;
            block::flush()?;
            for offset in (512..BYTES).step_by(4096) {
                let end = (offset + 4096).min(BYTES);
                block::write((offset / 512) as u64, &mut IMAGE[offset..end])?;
            }
            block::flush()?;
            let sum = checksum(&IMAGE[512..]);
            put64(&mut IMAGE, 32, generation);
            put64(&mut IMAGE, 40, sum);
            put32(&mut IMAGE, 28, 1);
            block::write(0, &mut IMAGE[..512])?;
            block::flush()?;
        }
        Ok(())
    })();
    result.map_err(fail)
}

pub fn init() {
    let result = (|| {
        block::init()?;
        let (sectors, readonly) = block::info()?;
        if sectors < SECTORS {
            return Err(FS_CORRUPT);
        }
        unsafe {
            for offset in (0..BYTES).step_by(4096) {
                let end = (offset + 4096).min(BYTES);
                block::read((offset / 512) as u64, &mut IMAGE[offset..end])?;
            }
            if &IMAGE[..8] == b"MINIKNEW" && IMAGE[8..].iter().all(|&b| b == 0) {
                if readonly {
                    return Err(READ_ONLY);
                }
                IMAGE[..8].copy_from_slice(MAGIC);
                put32(&mut IMAGE, 8, 2);
                put32(&mut IMAGE, 12, 512);
                put32(&mut IMAGE, 16, SECTORS as u32);
                put32(&mut IMAGE, 20, NODES as u32);
                put32(&mut IMAGE, 24, FILE_CAPACITY as u32);
                record_mut(0)[0] = 2;
                set_attributes(0, crate::access::ROOT, 0o755);
                commit()?;
                crate::log!("minikfs: explicitly provisioned new image\n");
            }
            validate_image()?;
            if version() == 1 {
                crate::log!("minikfs: legacy v1 is read-only; stop guest and use tools/upgrade-image.py SOURCE NEW_OUTPUT (source retained)\n");
            }
            MOUNTED = true;
            ERROR = 0;
        }
        crate::log!(
            "minikfs: /data mounted (v{}, 32 nodes, 4096 bytes/file, {})\n",
            unsafe { version() },
            if readonly || unsafe { version() } == 1 {
                "read-only"
            } else {
                "synchronous"
            }
        );
        Ok(())
    })();
    if let Err(error) = result {
        fail(error);
    }
}

pub fn info() -> StorageInfo {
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
            file_capacity: FILE_CAPACITY as u64,
            generation: if MOUNTED { get64(&IMAGE, 32) } else { 0 },
            error: ERROR,
        }
    }
}

pub fn flush() -> Result<(), i64> {
    check()?;
    block::flush().map_err(fail)
}

pub fn lookup(path: &str) -> Result<usize, i64> {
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
            crate::access::check(&stat(current)?, 1)?;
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

pub fn create(path: &str, directory: bool) -> Result<usize, i64> {
    match lookup(path) {
        Ok(_) => return Err(EXISTS),
        Err(NOT_FOUND) => {}
        Err(error) => return Err(error),
    }
    writable()?;
    let (path, filename) = path.rsplit_once('/').ok_or(INVALID)?;
    let parent_index = lookup(path)?;
    unsafe {
        if record(parent_index)[0] != 2 {
            return Err(NOT_DIR);
        }
        crate::access::check(&stat(parent_index)?, 3)?;
        let index = (1..NODES).find(|&i| record(i)[0] == 0).ok_or(DISK_FULL)?;
        let node = record_mut(index);
        node[0] = if directory { 2 } else { 1 };
        node[1] = filename.len() as u8;
        node[2..4].copy_from_slice(&(parent_index as u16).to_le_bytes());
        node[8..8 + filename.len()].copy_from_slice(filename.as_bytes());
        set_attributes(
            index,
            crate::process::identity(),
            if directory { 0o755 } else { 0o644 },
        );
        commit()?;
        Ok(index)
    }
}

pub fn read_dir(path: &str, ordinal: usize) -> Result<Option<DirectoryEntry>, i64> {
    let index = lookup(path)?;
    unsafe {
        if record(index)[0] != 2 {
            return Err(NOT_DIR);
        }
        crate::access::check(&stat(index)?, 5)?;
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

pub fn size(index: usize) -> Result<usize, i64> {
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

pub fn read_at(index: usize, offset: usize, output: &mut [u8]) -> Result<usize, i64> {
    let len = size(index)?;
    let count = output.len().min(len.saturating_sub(offset));
    if count != 0 {
        unsafe {
            output[..count]
                .copy_from_slice(&IMAGE[DATA + index * FILE_CAPACITY + offset..][..count]);
        }
    }
    Ok(count)
}

pub fn write_at(index: usize, offset: usize, bytes: &[u8]) -> Result<usize, i64> {
    let old_len = size(index)?;
    writable()?;
    if bytes.is_empty() {
        return Ok(0);
    }
    if offset >= FILE_CAPACITY {
        return Err(TOO_LARGE);
    }
    let length = bytes.len().min(FILE_CAPACITY - offset);
    let end = offset + length;
    unsafe {
        IMAGE[DATA + index * FILE_CAPACITY + offset..][..length].copy_from_slice(&bytes[..length]);
        put32(record_mut(index), 4, old_len.max(end) as u32);
    }
    commit()?;
    Ok(length)
}

pub fn writable() -> Result<(), i64> {
    check()?;
    if block::info()?.1 || unsafe { version() } == 1 {
        Err(READ_ONLY)
    } else {
        Ok(())
    }
}

pub fn stat(index: usize) -> Result<FileStat, i64> {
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

pub fn metadata(index: usize, identity: Identity, mode: u64) -> Result<(), i64> {
    stat(index)?;
    crate::access::mode(mode)?;
    writable()?;
    unsafe { set_attributes(index, identity, mode) };
    commit()
}
pub fn write(index: usize, bytes: &[u8]) -> Result<(), i64> {
    size(index)?;
    if bytes.len() > FILE_CAPACITY {
        return Err(TOO_LARGE);
    }
    writable()?;
    unsafe {
        let data = &mut IMAGE[DATA + index * FILE_CAPACITY..DATA + (index + 1) * FILE_CAPACITY];
        data.fill(0);
        data[..bytes.len()].copy_from_slice(bytes);
        put32(record_mut(index), 4, bytes.len() as u32);
    }
    commit()
}
