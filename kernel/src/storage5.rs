//! Disk-resident MinikFS v5. One bounded redo transaction per data block.
use crate::block;
use minik_abi::{
    DirectoryEntry, FileStat, Identity, StorageInfo, BUSY, DISK_FULL, EXISTS, FS_CORRUPT, INVALID, IS_DIR,
    MAX_PATH, NOT_DIR, NOT_EMPTY, NOT_FOUND, READ_ONLY, TOO_LARGE,
};

pub(crate) const PAYLOAD: usize = 3584;
const TX_SECTORS: usize = 16;
const INODES: u64 = 18;
const JOURNAL: &[u8; 8] = b"MINIKR05";
const EXTENT: &[u8; 8] = b"MINIKB05";
const MAX_REFS: usize = 256;

#[derive(Clone, Copy)]
struct Volume {
    sectors: u64,
    nodes: usize,
    bitmap: u64,
    data: u64,
    blocks: usize,
    generation: u64,
    used: usize,
    readonly: bool,
}
static mut VOLUME: Volume = Volume {
    sectors: 0,
    nodes: 0,
    bitmap: 0,
    data: 0,
    blocks: 0,
    generation: 0,
    used: 0,
    readonly: false,
};
static mut ACTIVE: bool = false;
static mut ERROR: i64 = 0;
static mut REFS: [(usize, usize); MAX_REFS] = [(0, 0); MAX_REFS];
// Protected by the existing reentrant storage lease. Only copied values cross awaits.
static mut STAGED: [[u8; 512]; TX_SECTORS] = [[0; 512]; TX_SECTORS];
static mut DATA_BUFFER: [u8; PAYLOAD] = [0; PAYLOAD];
static ZEROS: [u8; PAYLOAD] = [0; PAYLOAD];
static mut CURSOR: Option<(usize, usize, usize)> = None;
static mut OVERLAY_TARGETS: [u64; TX_SECTORS] = [0; TX_SECTORS];
static mut OVERLAY_COUNT: usize = 0;

pub fn active() -> bool {
    unsafe { ACTIVE }
}
fn volume() -> Volume {
    unsafe { VOLUME }
}
pub fn capacity() -> usize {
    volume().blocks * PAYLOAD
}
pub(crate) fn check() -> Result<(), i64> {
    if unsafe { ERROR } == 0 {
        Ok(())
    } else {
        Err(unsafe { ERROR })
    }
}
pub(crate) fn fail(error: i64) -> i64 {
    unsafe { ERROR = error };
    super::storage::fail(error)
}
fn get32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}
fn get64(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}
fn put32(b: &mut [u8], at: usize, n: u32) {
    b[at..at + 4].copy_from_slice(&n.to_le_bytes());
}
fn put64(b: &mut [u8], at: usize, n: u64) {
    b[at..at + 8].copy_from_slice(&n.to_le_bytes());
}
fn sum(b: &[u8]) -> u64 {
    b.iter().fold(0xcbf29ce484222325, |s, b| {
        (s ^ u64::from(*b)).wrapping_mul(0x100000001b3)
    })
}
fn seal(b: &mut [u8; 512]) {
    let checksum = sum(&b[..504]);
    put64(b, 504, checksum);
}
fn sealed(b: &[u8; 512]) -> bool {
    get64(b, 504) == sum(&b[..504])
}
async fn read(sector: u64) -> Result<[u8; 512], i64> {
    unsafe {
        if let Some(i) = OVERLAY_TARGETS[..OVERLAY_COUNT]
            .iter()
            .position(|&s| s == sector)
        {
            return Ok(STAGED[i]);
        }
    }
    let mut b = [0; 512];
    block::read(sector, &mut b).await.map_err(fail)?;
    Ok(b)
}
async fn phase(name: &str) {
    super::storage::crash_phase(name).await;
}
fn refs(index: usize) -> usize {
    unsafe {
        REFS.iter()
            .find(|r| r.1 != 0 && r.0 == index)
            .map_or(0, |r| r.1)
    }
}
pub fn retain(index: usize) {
    assert!(index < volume().nodes);
    unsafe {
        let slot = REFS
            .iter()
            .position(|r| r.1 != 0 && r.0 == index)
            .or_else(|| REFS.iter().position(|r| r.1 == 0))
            .expect("bounded live inode references");
        REFS[slot] = (index, REFS[slot].1 + 1);
    }
}
pub fn release(index: usize) {
    unsafe {
        let slot = REFS
            .iter()
            .position(|r| r.1 != 0 && r.0 == index)
            .expect("live inode reference");
        REFS[slot].1 -= 1;
    }
}
pub fn info() -> StorageInfo {
    let v = volume();
    let mounted = unsafe { ERROR } == 0;
    StorageInfo {
        sectors: v.sectors,
        mounted: u64::from(mounted),
        readonly: u64::from(v.readonly),
        used_nodes: if mounted { v.used as u64 } else { 0 },
        total_nodes: v.nodes as u64,
        file_capacity: capacity() as u64,
        generation: if mounted { v.generation } else { 0 },
        error: unsafe { ERROR },
    }
}

#[derive(Clone, Copy)]
struct Node([u8; 512]);
impl Node {
    fn kind(&self) -> u8 {
        self.0[0]
    }
    fn linked(&self) -> bool {
        self.kind() != 0 && self.0[2] == 0
    }
    fn parent(&self) -> usize {
        get32(&self.0, 4) as usize
    }
    fn length(&self) -> usize {
        get64(&self.0, 8) as usize
    }
    fn head(&self) -> usize {
        get32(&self.0, 16) as usize
    }
    fn tail(&self) -> usize {
        get32(&self.0, 20) as usize
    }
    fn name(&self) -> &[u8] {
        &self.0[40..40 + self.0[1] as usize]
    }
    fn resize(&mut self, len: usize) {
        put64(&mut self.0, 8, len as u64);
    }
}
async fn node(index: usize) -> Result<Node, i64> {
    check()?;
    if index >= volume().nodes {
        return Err(NOT_FOUND);
    }
    let b = read(INODES + index as u64).await?;
    if b[0] == 0 {
        return Err(NOT_FOUND);
    }
    if !sealed(&b) || b[1] >= 48 {
        return Err(fail(FS_CORRUPT));
    }
    Ok(Node(b))
}
fn stat_value(index: usize, n: &Node) -> FileStat {
    FileStat {
        node: 64 + index as u64,
        size: n.length() as u64,
        kind: u64::from(n.kind() == 2),
        uid: get32(&n.0, 24),
        gid: get32(&n.0, 28),
        mode: get32(&n.0, 32) as u64,
    }
}
pub async fn stat(index: usize) -> Result<FileStat, i64> {
    Ok(stat_value(index, &node(index).await?))
}
pub async fn size(index: usize) -> Result<usize, i64> {
    let n = node(index).await?;
    if n.kind() == 2 {
        Err(IS_DIR)
    } else {
        Ok(n.length())
    }
}
pub async fn writable() -> Result<(), i64> {
    check()?;
    if block::info().map_err(fail)?.1 {
        Err(READ_ONLY)
    } else {
        Ok(())
    }
}

struct Transaction {
    count: usize,
    targets: [u64; TX_SECTORS],
}

struct RecoveryView;
impl RecoveryView {
    fn new(targets: &[u64]) -> Self {
        unsafe {
            assert_eq!(OVERLAY_COUNT, 0);
            OVERLAY_TARGETS[..targets.len()].copy_from_slice(targets);
            OVERLAY_COUNT = targets.len();
        }
        Self
    }
}
impl Drop for RecoveryView {
    fn drop(&mut self) {
        unsafe {
            OVERLAY_COUNT = 0;
        }
    }
}
impl Transaction {
    fn new() -> Self {
        Self {
            count: 0,
            targets: [0; TX_SECTORS],
        }
    }
    fn set(&mut self, sector: u64, bytes: [u8; 512]) {
        let i = self.targets[..self.count]
            .iter()
            .position(|&s| s == sector)
            .unwrap_or(self.count);
        assert!(i < TX_SECTORS);
        if i == self.count {
            self.count += 1;
        }
        self.targets[i] = sector;
        unsafe {
            STAGED[i] = bytes;
        }
    }
    fn inode(&mut self, index: usize, mut n: Node) {
        if n.kind() != 0 {
            seal(&mut n.0);
        }
        self.set(INODES + index as u64, n.0);
    }
    async fn commit(mut self) -> Result<(), i64> {
        writable().await?;
        let generation = volume()
            .generation
            .checked_add(1)
            .filter(|&g| g < u64::MAX)
            .ok_or(FS_CORRUPT)?;
        let mut header = read(0).await?;
        put64(&mut header, 32, generation);
        seal(&mut header);
        self.set(0, header);
        let mut marker = [0; 512];
        marker[..8].copy_from_slice(JOURNAL);
        put32(&mut marker, 8, self.count as u32);
        for i in 0..self.count {
            put64(&mut marker, 16 + i * 16, self.targets[i]);
            let mut bytes = unsafe { STAGED[i] };
            put64(&mut marker, 24 + i * 16, sum(&bytes));
            block::write(2 + i as u64, &mut bytes).await.map_err(fail)?;
            phase("v5-journal-write").await;
        }
        block::flush().await.map_err(fail)?;
        phase("v5-staged").await;
        seal(&mut marker);
        block::write(1, &mut marker).await.map_err(fail)?;
        block::flush().await.map_err(fail)?;
        phase("v5-commit").await;
        for i in 0..self.count {
            let mut bytes = unsafe { STAGED[i] };
            block::write(self.targets[i], &mut bytes)
                .await
                .map_err(fail)?;
            phase("v5-main-write").await;
        }
        block::flush().await.map_err(fail)?;
        phase("v5-applied").await;
        block::write(1, &mut [0; 512]).await.map_err(fail)?;
        block::flush().await.map_err(fail)?;
        unsafe {
            VOLUME.generation = generation;
        }
        phase("v5-cleared").await;
        Ok(())
    }
}

async fn recover() -> Result<(), i64> {
    let marker = read(1).await?;
    if marker.iter().all(|&b| b == 0) {
        return Ok(());
    }
    if volume().readonly {
        return Err(READ_ONLY);
    }
    let count = get32(&marker, 8) as usize;
    if &marker[..8] != JOURNAL
        || !sealed(&marker)
        || !(1..=TX_SECTORS).contains(&count)
        || marker[12..16]
            .iter()
            .chain(marker[16 + count * 16..504].iter())
            .any(|&b| b != 0)
    {
        return Err(FS_CORRUPT);
    }
    let mut tx = Transaction::new();
    for i in 0..count {
        let target = get64(&marker, 16 + i * 16);
        let v = volume();
        let metadata = (INODES..v.bitmap + v.blocks.div_ceil(4096) as u64).contains(&target);
        let data = (v.data..v.data + v.blocks as u64 * 8).contains(&target);
        if (target != 0 && !metadata && !data) || tx.targets[..i].contains(&target) {
            return Err(FS_CORRUPT);
        }
        let data = read(2 + i as u64).await?;
        if sum(&data) != get64(&marker, 24 + i * 16) {
            return Err(FS_CORRUPT);
        }
        tx.set(target, data);
    }
    let header = tx.targets[..count]
        .iter()
        .position(|&t| t == 0)
        .ok_or(FS_CORRUPT)?;
    let old = read(0).await?;
    let new = unsafe { STAGED[header] };
    if !sealed(&new)
        || new[..32] != old[..32]
        || new[40..504] != old[40..504]
        || get64(&new, 32) == 0
        || get64(&new, 32) == u64::MAX
        || !(get64(&new, 32) == get64(&old, 32)
            || get64(&new, 32) == get64(&old, 32).checked_add(1).ok_or(FS_CORRUPT)?)
    {
        return Err(FS_CORRUPT);
    }
    let view = RecoveryView::new(&tx.targets[..count]);
    let validation = validate_volume().await;
    drop(view);
    validation?;
    for i in 0..count {
        let mut bytes = unsafe { STAGED[i] };
        block::write(tx.targets[i], &mut bytes)
            .await
            .map_err(fail)?;
        phase("v5-recovery-write").await;
    }
    block::flush().await.map_err(fail)?;
    phase("v5-recovery-applied").await;
    block::write(1, &mut [0; 512]).await.map_err(fail)?;
    block::flush().await.map_err(fail)?;
    crate::log!("minikfs: recovered v5 committed transaction\n");
    Ok(())
}

fn block_sector(id: usize) -> Result<u64, i64> {
    if id == 0 || id > volume().blocks {
        return Err(FS_CORRUPT);
    }
    Ok(volume().data + (id as u64 - 1) * 8)
}
async fn bit(id: usize) -> Result<bool, i64> {
    block_sector(id)?;
    let b = read(volume().bitmap + (id as u64 - 1) / 4096).await?;
    Ok(b[(id - 1) % 4096 / 8] & (1 << ((id - 1) % 8)) != 0)
}
async fn bitmap(tx: &mut Transaction, id: usize, allocated: bool) -> Result<(), i64> {
    let sector = volume().bitmap + (id as u64 - 1) / 4096;
    let mut b = read(sector).await?;
    let mask = 1 << ((id - 1) % 8);
    if allocated {
        b[(id - 1) % 4096 / 8] |= mask;
    } else {
        b[(id - 1) % 4096 / 8] &= !mask;
    }
    tx.set(sector, b);
    Ok(())
}
async fn allocate() -> Result<usize, i64> {
    let v = volume();
    for base in (0..v.blocks).step_by(4096) {
        let b = read(v.bitmap + base as u64 / 4096).await?;
        for i in 0..4096.min(v.blocks - base) {
            if b[i / 8] & (1 << (i % 8)) == 0 {
                return Ok(base + i + 1);
            }
        }
    }
    Err(DISK_FULL)
}
async fn extent(id: usize, owner: usize, ordinal: usize) -> Result<[u8; 512], i64> {
    let b = read(block_sector(id)?).await?;
    if &b[..8] != EXTENT
        || !sealed(&b)
        || get32(&b, 12) as usize != owner
        || get32(&b, 16) as usize != ordinal
        || b[20..24].iter().chain(b[32..504].iter()).any(|&b| b != 0)
        || get32(&b, 8) as usize > volume().blocks
    {
        return Err(fail(FS_CORRUPT));
    }
    Ok(b)
}
async fn locate(index: usize, n: &Node, ordinal: usize) -> Result<(usize, usize), i64> {
    if ordinal >= n.length().div_ceil(PAYLOAD) {
        return Err(FS_CORRUPT);
    }
    let cursor = unsafe { CURSOR };
    let (mut id, first) = match cursor {
        Some((owner, step, id)) if owner == index && step <= ordinal => (id, step),
        _ => (n.head(), 0),
    };
    let mut previous = 0;
    // A shrink needs the preceding extent, so it clears this cursor first.
    for i in first..=ordinal {
        let b = extent(id, index, i).await?;
        if i == ordinal {
            unsafe {
                CURSOR = Some((index, ordinal, id));
            }
            return Ok((id, previous));
        }
        previous = id;
        id = get32(&b, 8) as usize;
    }
    Err(FS_CORRUPT)
}
async fn payload(id: usize, header: &[u8; 512]) -> Result<(), i64> {
    let sector = block_sector(id)? + 1;
    for i in 0..7 {
        let bytes = read(sector + i as u64).await?;
        unsafe {
            DATA_BUFFER[i * 512..(i + 1) * 512].copy_from_slice(&bytes);
        }
    }
    if unsafe { sum(&DATA_BUFFER) } != get64(header, 24) {
        return Err(fail(FS_CORRUPT));
    }
    Ok(())
}
fn stage_extent(tx: &mut Transaction, id: usize, mut header: [u8; 512]) -> Result<(), i64> {
    put64(&mut header, 24, unsafe { sum(&DATA_BUFFER) });
    seal(&mut header);
    let sector = block_sector(id)?;
    tx.set(sector, header);
    for i in 0..7 {
        tx.set(sector + 1 + i as u64, unsafe {
            DATA_BUFFER[i * 512..(i + 1) * 512].try_into().unwrap()
        });
    }
    Ok(())
}

pub async fn init(sectors: u64, readonly: bool) -> Result<(), i64> {
    unsafe {
        ACTIVE = true;
        ERROR = 0;
    }
    let b = read(0).await?;
    let nodes = get32(&b, 20) as usize;
    let bitmap_start = get64(&b, 40);
    let data = get64(&b, 48);
    let blocks = get32(&b, 56) as usize;
    if &b[..8] != b"MINIKFS\0"
        || get32(&b, 8) != 5
        || get32(&b, 12) != 512
        || get32(&b, 16) as u64 != sectors
        || !(64..=65536).contains(&nodes)
        || get32(&b, 24) != PAYLOAD as u32
        || get32(&b, 28) != 1
        || get64(&b, 32) == 0
        || get64(&b, 32) == u64::MAX
        || bitmap_start != INODES + nodes as u64
        || blocks == 0
        || blocks > 1_048_576
        || data != (bitmap_start + blocks.div_ceil(4096) as u64).next_multiple_of(8)
        || data + blocks as u64 * 8 > sectors
        || (bitmap_start + (blocks + 1).div_ceil(4096) as u64).next_multiple_of(8)
            + (blocks as u64 + 1) * 8
            <= sectors
        || b[60..504].iter().any(|&b| b != 0)
        || !sealed(&b)
    {
        return Err(FS_CORRUPT);
    }
    unsafe {
        VOLUME = Volume {
            sectors,
            nodes,
            bitmap: bitmap_start,
            data,
            blocks,
            generation: get64(&b, 32),
            used: 0,
            readonly,
        };
    }
    recover().await?;
    unsafe {
        VOLUME.generation = get64(&read(0).await?, 32);
    }
    validate_volume().await?;
    crate::log!(
        "minikfs: /data mounted (v5, {} inode quota, {} allocated-block capacity, {})\n",
        nodes,
        capacity(),
        if readonly {
            "read-only"
        } else {
            "synchronous chunk transactions"
        }
    );
    Ok(())
}

async fn validate_volume() -> Result<(), i64> {
    let v = volume();
    let nodes = v.nodes;
    let blocks = v.blocks;
    let bitmap_start = v.bitmap;
    let mut used = 0;
    let mut referenced = 0;
    for index in 0..nodes {
        let b = read(INODES + index as u64).await?;
        if b[0] == 0 {
            if index == 0 || b.iter().any(|&b| b != 0) {
                return Err(FS_CORRUPT);
            }
            continue;
        }
        let n = Node(b);
        if !sealed(&b)
            || !matches!(b[0], 1 | 2)
            || b[1] >= 48
            || b[2] > 1
            || b[3] != 0
            || n.parent() >= nodes
            || n.length() > capacity()
            || get32(&b, 32) & !0o777 != 0
            || b[36..40]
                .iter()
                .chain(b[40 + b[1] as usize..504].iter())
                .any(|&b| b != 0)
            || (n.kind() == 2 && (n.length() != 0 || n.head() != 0 || n.tail() != 0))
            || (n.length() == 0 && (n.head() != 0 || n.tail() != 0))
        {
            return Err(FS_CORRUPT);
        }
        if index == 0 {
            if !n.linked() || n.kind() != 2 || n.parent() != 0 || !n.name().is_empty() {
                return Err(FS_CORRUPT);
            }
        } else {
            valid_name(n.name()).map_err(|_| FS_CORRUPT)?;
            if n.linked() {
                let p = node(n.parent()).await.map_err(|_| FS_CORRUPT)?;
                if p.kind() != 2 || !p.linked() {
                    return Err(FS_CORRUPT);
                }
                let mut path = [0; MAX_PATH];
                node_path(index, &mut path).await.map_err(|_| FS_CORRUPT)?;
                for other in 1..index {
                    match node(other).await {
                        Ok(o) if o.linked() && o.parent() == n.parent() && o.name() == n.name() => {
                            return Err(FS_CORRUPT)
                        }
                        Ok(_) | Err(NOT_FOUND) => (),
                        Err(e) => return Err(e),
                    }
                }
            } else if n.kind() != 1 {
                return Err(FS_CORRUPT);
            }
        }
        used += usize::from(n.linked());
        let mut id = n.head();
        let count = n.length().div_ceil(PAYLOAD);
        for ordinal in 0..count {
            if !bit(id).await? {
                return Err(FS_CORRUPT);
            }
            let h = extent(id, index, ordinal).await?;
            payload(id, &h).await?;
            if ordinal + 1 == count {
                if id != n.tail()
                    || get32(&h, 8) != 0
                    || unsafe {
                        DATA_BUFFER[n.length() - ordinal * PAYLOAD..]
                            .iter()
                            .any(|&b| b != 0)
                    }
                {
                    return Err(FS_CORRUPT);
                }
            }
            referenced += 1;
            id = get32(&h, 8) as usize;
        }
    }
    let mut allocated = 0;
    for base in (0..blocks.div_ceil(4096) * 4096).step_by(4096) {
        let b = read(bitmap_start + base as u64 / 4096).await?;
        for i in 0..4096 {
            if b[i / 8] & (1 << (i % 8)) != 0 {
                if base + i >= blocks {
                    return Err(FS_CORRUPT);
                }
                allocated += 1;
            }
        }
    }
    if allocated != referenced {
        return Err(FS_CORRUPT);
    }
    unsafe {
        VOLUME.used = used;
    }
    Ok(())
}

fn valid_name(name: &[u8]) -> Result<(), i64> {
    if name.is_empty()
        || name.len() >= 48
        || name == b"."
        || name == b".."
        || name.iter().any(|&b| b == 0 || b == b'/')
        || core::str::from_utf8(name).is_err()
    {
        Err(INVALID)
    } else {
        Ok(())
    }
}
pub async fn lookup(path: &str) -> Result<usize, i64> {
    check()?;
    let relative = path.strip_prefix("/data").ok_or(INVALID)?;
    if !relative.is_empty() && !relative.starts_with('/') {
        return Err(INVALID);
    }
    let mut current = 0;
    for part in relative.split('/').filter(|p| !p.is_empty()) {
        valid_name(part.as_bytes())?;
        let n = node(current).await?;
        if n.kind() != 2 {
            return Err(NOT_DIR);
        }
        crate::access::check(&stat_value(current, &n), 1)?;
        let mut found = None;
        for i in 1..volume().nodes {
            match node(i).await {
                Ok(n) if n.linked() && n.parent() == current && n.name() == part.as_bytes() => {
                    found = Some(i);
                    break;
                }
                Ok(_) | Err(NOT_FOUND) => (),
                Err(e) => return Err(e),
            }
        }
        current = found.ok_or(NOT_FOUND)?;
    }
    Ok(current)
}
pub async fn node_path(index: usize, output: &mut [u8; MAX_PATH]) -> Result<usize, i64> {
    let mut current = index;
    let mut start = MAX_PATH;
    for _ in 0..MAX_PATH {
        let n = node(current).await?;
        if !n.linked() {
            return Err(NOT_FOUND);
        }
        if current == 0 {
            start = start.checked_sub(5).ok_or(TOO_LARGE)?;
            output[start..start + 5].copy_from_slice(b"/data");
            let len = MAX_PATH - start;
            output.copy_within(start.., 0);
            return Ok(len);
        }
        start = start.checked_sub(n.name().len() + 1).ok_or(TOO_LARGE)?;
        output[start] = b'/';
        output[start + 1..start + 1 + n.name().len()].copy_from_slice(n.name());
        current = n.parent();
    }
    Err(FS_CORRUPT)
}
async fn reclaim() -> Result<(), i64> {
    for i in 1..volume().nodes {
        match node(i).await {
            Ok(n) if !n.linked() && refs(i) == 0 => {
                resize(i, 0).await?;
                let mut tx = Transaction::new();
                tx.inode(i, Node([0; 512]));
                tx.commit().await?;
            }
            Ok(_) | Err(NOT_FOUND) => (),
            Err(e) => return Err(e),
        }
    }
    Ok(())
}
pub async fn create_mode(path: &str, directory: bool, mode: Option<u64>) -> Result<usize, i64> {
    if let Some(mode) = mode {
        crate::access::mode(mode)?;
    }
    match lookup(path).await {
        Ok(_) => return Err(minik_abi::EXISTS),
        Err(NOT_FOUND) => (),
        Err(e) => return Err(e),
    }
    writable().await?;
    let (parent, name) = path.rsplit_once('/').ok_or(INVALID)?;
    valid_name(name.as_bytes())?;
    let parent = lookup(parent).await?;
    let p = node(parent).await?;
    if p.kind() != 2 {
        return Err(NOT_DIR);
    }
    crate::access::check(&stat_value(parent, &p), 3)?;
    reclaim().await?;
    for i in 1..volume().nodes {
        match node(i).await {
            Err(NOT_FOUND) => {
                let mut n = Node([0; 512]);
                n.0[0] = if directory { 2 } else { 1 };
                n.0[1] = name.len() as u8;
                put32(&mut n.0, 4, parent as u32);
                n.0[40..40 + name.len()].copy_from_slice(name.as_bytes());
                let identity = crate::process::identity();
                put32(&mut n.0, 24, identity.uid);
                put32(&mut n.0, 28, identity.gid);
                put32(
                    &mut n.0,
                    32,
                    mode.unwrap_or(if directory { 0o755 } else { 0o644 }) as u32,
                );
                let mut tx = Transaction::new();
                tx.inode(i, n);
                tx.commit().await?;
                unsafe {
                    VOLUME.used += 1;
                }
                return Ok(i);
            }
            Ok(_) => (),
            Err(e) => return Err(e),
        }
    }
    Err(DISK_FULL)
}
pub async fn read_dir(path: &str, ordinal: usize) -> Result<Option<DirectoryEntry>, i64> {
    let index = lookup(path).await?;
    let n = node(index).await?;
    if n.kind() != 2 {
        return Err(NOT_DIR);
    }
    crate::access::check(&stat_value(index, &n), 5)?;
    let mut seen = 0;
    for i in 1..volume().nodes {
        match node(i).await {
            Ok(n) if n.linked() && n.parent() == index => {
                if seen == ordinal {
                    let mut e = DirectoryEntry::EMPTY;
                    e.name[..n.name().len()].copy_from_slice(n.name());
                    e.kind = u64::from(n.kind() == 2);
                    e.size = n.length() as u64;
                    return Ok(Some(e));
                }
                seen += 1;
            }
            Ok(_) | Err(NOT_FOUND) => (),
            Err(e) => return Err(e),
        }
    }
    Ok(None)
}
pub async fn read_at(index: usize, offset: usize, output: &mut [u8]) -> Result<usize, i64> {
    let n = node(index).await?;
    if n.kind() == 2 {
        return Err(IS_DIR);
    }
    let count = output.len().min(n.length().saturating_sub(offset));
    if count == 0 {
        return Ok(0);
    }
    let (mut id, _) = locate(index, &n, offset / PAYLOAD).await?;
    let mut copied = 0;
    while copied < count {
        let address = offset + copied;
        let h = extent(id, index, address / PAYLOAD).await?;
        payload(id, &h).await?;
        let start = address % PAYLOAD;
        let amount = (PAYLOAD - start).min(count - copied);
        unsafe {
            output[copied..copied + amount].copy_from_slice(&DATA_BUFFER[start..start + amount]);
        }
        copied += amount;
        id = get32(&h, 8) as usize;
    }
    Ok(count)
}

async fn write_chunk(index: usize, offset: usize, bytes: &[u8]) -> Result<usize, i64> {
    let mut n = node(index).await?;
    let ordinal = offset / PAYLOAD;
    let start = offset % PAYLOAD;
    let count = bytes.len().min(PAYLOAD - start);
    let mut tx = Transaction::new();
    let (id, h) = if ordinal == n.length().div_ceil(PAYLOAD) {
        let id = allocate().await?;
        bitmap(&mut tx, id, true).await?;
        if n.tail() != 0 {
            let mut previous = extent(n.tail(), index, ordinal - 1).await?;
            put32(&mut previous, 8, id as u32);
            seal(&mut previous);
            tx.set(block_sector(n.tail())?, previous);
        } else {
            put32(&mut n.0, 16, id as u32);
        }
        put32(&mut n.0, 20, id as u32);
        let mut h = [0; 512];
        h[..8].copy_from_slice(EXTENT);
        put32(&mut h, 12, index as u32);
        put32(&mut h, 16, ordinal as u32);
        unsafe {
            DATA_BUFFER.fill(0);
        }
        (id, h)
    } else {
        let id = if ordinal + 1 == n.length().div_ceil(PAYLOAD) {
            n.tail()
        } else {
            locate(index, &n, ordinal).await?.0
        };
        let h = extent(id, index, ordinal).await?;
        payload(id, &h).await?;
        (id, h)
    };
    unsafe {
        DATA_BUFFER[start..start + count].copy_from_slice(&bytes[..count]);
    }
    n.resize(n.length().max(offset + count));
    stage_extent(&mut tx, id, h)?;
    tx.inode(index, n);
    tx.commit().await?;
    Ok(count)
}
pub async fn write_at(index: usize, offset: usize, bytes: &[u8]) -> Result<usize, i64> {
    size(index).await?;
    writable().await?;
    if bytes.is_empty() {
        return Ok(0);
    }
    if offset >= capacity() {
        return Err(TOO_LARGE);
    }
    let length = bytes.len().min(capacity() - offset);
    reclaim().await?;
    let old = size(index).await?;
    if offset > old {
        truncate(index, offset).await?;
    }
    let mut written = 0;
    while written < length {
        match write_chunk(index, offset + written, &bytes[written..length]).await {
            Ok(n) => written += n,
            Err(DISK_FULL) if written != 0 => return Ok(written),
            Err(e) => return Err(e),
        }
    }
    Ok(written)
}
pub async fn truncate(index: usize, length: usize) -> Result<(), i64> {
    size(index).await?;
    writable().await?;
    if length > capacity() {
        return Err(TOO_LARGE);
    }
    reclaim().await?;
    resize(index, length).await
}
async fn resize(index: usize, length: usize) -> Result<(), i64> {
    loop {
        let mut n = node(index).await?;
        let old = n.length();
        if old == length {
            return Ok(());
        }
        if old < length {
            let count = (PAYLOAD - old % PAYLOAD).min(length - old);
            write_chunk(index, old, &ZEROS[..count]).await?;
            continue;
        }
        unsafe {
            CURSOR = None;
        }
        let ordinal = (old - 1) / PAYLOAD;
        let (id, previous) = locate(index, &n, ordinal).await?;
        let start = ordinal * PAYLOAD;
        let mut tx = Transaction::new();
        if length <= start {
            bitmap(&mut tx, id, false).await?;
            if previous == 0 {
                put32(&mut n.0, 16, 0);
            } else {
                let mut h = extent(previous, index, ordinal - 1).await?;
                put32(&mut h, 8, 0);
                seal(&mut h);
                tx.set(block_sector(previous)?, h);
            }
            put32(&mut n.0, 20, previous as u32);
            n.resize(start);
        } else {
            let h = extent(id, index, ordinal).await?;
            payload(id, &h).await?;
            unsafe {
                DATA_BUFFER[length - start..].fill(0);
            }
            stage_extent(&mut tx, id, h)?;
            n.resize(length);
        }
        tx.inode(index, n);
        tx.commit().await?;
    }
}
pub async fn write(index: usize, bytes: &[u8]) -> Result<(), i64> {
    if bytes.len() > capacity() {
        return Err(TOO_LARGE);
    }
    truncate(index, 0).await?;
    let n = write_at(index, 0, bytes).await?;
    if n != bytes.len() {
        return Err(DISK_FULL);
    }
    Ok(())
}
pub async fn metadata(index: usize, identity: Identity, mode: u64) -> Result<(), i64> {
    let mut n = node(index).await?;
    crate::access::mode(mode)?;
    writable().await?;
    put32(&mut n.0, 24, identity.uid);
    put32(&mut n.0, 28, identity.gid);
    put32(&mut n.0, 32, mode as u32);
    let mut tx = Transaction::new();
    tx.inode(index, n);
    tx.commit().await
}
async fn removable(index: usize, n: &Node) -> Result<(), i64> {
    if index == 0 {
        return Err(BUSY);
    }
    if n.kind() == 2 {
        for i in 1..volume().nodes {
            match node(i).await {
                Ok(n) if n.linked() && n.parent() == index => return Err(NOT_EMPTY),
                Ok(_) | Err(NOT_FOUND) => (),
                Err(e) => return Err(e),
            }
        }
        if refs(index) != 0 {
            return Err(BUSY);
        }
    }
    Ok(())
}
fn orphan(n: &mut Node) {
    if n.kind() == 2 {
        n.0.fill(0);
    } else {
        n.0[2] = 1;
    }
}
pub async fn unlink(path: &str) -> Result<(), i64> {
    let index = lookup(path).await?;
    let mut n = node(index).await?;
    writable().await?;
    crate::access::check(&stat(n.parent()).await?, 3)?;
    removable(index, &n).await?;
    orphan(&mut n);
    let mut tx = Transaction::new();
    tx.inode(index, n);
    tx.commit().await?;
    unsafe {
        VOLUME.used -= 1;
    }
    reclaim().await
}
pub async fn rename(old: &str, new: &str, no_replace: bool) -> Result<(), i64> {
    let source = lookup(old).await?;
    if source == 0 {
        return Err(BUSY);
    }
    writable().await?;
    let mut n = node(source).await?;
    let (parent, name) = new.rsplit_once('/').ok_or(INVALID)?;
    valid_name(name.as_bytes())?;
    let parent = lookup(parent).await?;
    if node(parent).await?.kind() != 2 {
        return Err(NOT_DIR);
    }
    crate::access::check(&stat(n.parent()).await?, 3)?;
    crate::access::check(&stat(parent).await?, 3)?;
    let mut current = parent;
    for _ in 0..MAX_PATH {
        if current == source {
            return Err(INVALID);
        }
        if current == 0 {
            break;
        }
        current = node(current).await?.parent();
    }
    if current != 0 {
        return Err(FS_CORRUPT);
    }
    for i in 1..volume().nodes {
        let mut path = [0; MAX_PATH];
        match node_path(i, &mut path).await {
            Ok(len) => {
                let p = &path[..len];
                if (p == old.as_bytes()
                    || p.starts_with(old.as_bytes()) && p.get(old.len()) == Some(&b'/'))
                    && new.len() + len - old.len() > MAX_PATH
                {
                    return Err(TOO_LARGE);
                }
            }
            Err(NOT_FOUND) => (),
            Err(e) => return Err(e),
        }
    }
    let target = match lookup(new).await {
        Ok(i) => Some(i),
        Err(NOT_FOUND) => None,
        Err(e) => return Err(e),
    };
    if no_replace && target.is_some() {
        return Err(EXISTS);
    }
    if target == Some(source) {
        return Ok(());
    }
    let mut tx = Transaction::new();
    if let Some(i) = target {
        let mut t = node(i).await?;
        if t.kind() != n.kind() {
            return Err(if t.kind() == 2 { IS_DIR } else { NOT_DIR });
        }
        removable(i, &t).await?;
        orphan(&mut t);
        tx.inode(i, t);
    }
    n.0[1] = name.len() as u8;
    n.0[40..88].fill(0);
    n.0[40..40 + name.len()].copy_from_slice(name.as_bytes());
    put32(&mut n.0, 4, parent as u32);
    tx.inode(source, n);
    tx.commit().await?;
    if target.is_some() {
        unsafe {
            VOLUME.used -= 1;
        }
    }
    reclaim().await
}
