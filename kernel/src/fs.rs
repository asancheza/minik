use minik_abi::{
    DirectoryEntry, FileStat, Identity, EXISTS, FILE_CAPACITY, INVALID, IS_DIR, MAX_PATH, NOT_DIR,
    NOT_FOUND, NO_MEMORY, READ_ONLY, TOO_LARGE,
};

const MAX_NODES: usize = 64;

struct Node {
    used: bool,
    directory: bool,
    parent: usize,
    name: [u8; 48],
    name_len: usize,
    executable: Option<&'static [u8]>,
    data: [u8; FILE_CAPACITY],
    len: usize,
    uid: u32,
    gid: u32,
    mode: u64,
}

impl Node {
    const EMPTY: Self = Self {
        used: false,
        directory: false,
        parent: 0,
        name: [0; 48],
        name_len: 0,
        executable: None,
        data: [0; FILE_CAPACITY],
        len: 0,
        uid: 0,
        gid: 0,
        mode: 0,
    };
}

static mut NODES: [Node; MAX_NODES] = [const { Node::EMPTY }; MAX_NODES];

pub fn init() {
    unsafe {
        NODES[0].used = true;
        NODES[0].directory = true;
        NODES[0].mode = 0o755;
    }
    create("/bin", true).expect("create /bin");
    create("/etc", true).expect("create /etc");
    create("/tmp", true).expect("create /tmp");
    chmod("/tmp", 0o777).expect("public /tmp");
    create("/data", true).expect("reserve /data mount");
    create("/etc/motd", false).expect("create motd");
    write(
        "/etc/motd",
        b"Welcome to Minik: our own Rust kernel and user programs.\n",
    )
    .expect("write motd");

    macro_rules! executable {
        ($name:literal) => {{
            let index = create(concat!("/bin/", $name), false).expect("create executable");
            unsafe {
                NODES[index].executable =
                    Some(include_bytes!(concat!(env!("MINIK_USER_DIR"), "/", $name)));
                NODES[index].mode = 0o755;
            }
        }};
    }
    executable!("init");
    executable!("sh");
    executable!("help");
    executable!("ls");
    executable!("echo");
    executable!("cat");
    executable!("ps");
    executable!("mem");
    executable!("mkdir");
    executable!("touch");
    executable!("write");
    executable!("halt");
    executable!("fault");
    executable!("probe");
    executable!("ip");
    executable!("arp");
    executable!("ping");
    executable!("nslookup");
    executable!("udp");
    executable!("tcp");
    executable!("netprobe");
    executable!("python");
    executable!("curl");
    executable!("browse");
    executable!("explore");
    executable!("snake");
    executable!("mines");
    executable!("connect4");
    executable!("wc");
    executable!("head");
    executable!("tail");
    executable!("grep");
    executable!("free");
    executable!("disk");
    executable!("control");
    executable!("pkg");
}

fn validate(path: &str) -> Result<(), i64> {
    if !path.starts_with('/') || path.len() > MAX_PATH || path.as_bytes().contains(&0) {
        return Err(INVALID);
    }
    if path != "/" && (path.ends_with('/') || path.contains("//")) {
        return Err(INVALID);
    }
    for part in path.split('/').filter(|part| !part.is_empty()) {
        if part == "." || part == ".." || part.len() >= 48 {
            return Err(INVALID);
        }
    }
    Ok(())
}

fn lookup(path: &str) -> Result<usize, i64> {
    validate(path)?;
    let mut current = 0;
    for part in path.split('/').filter(|part| !part.is_empty()) {
        unsafe {
            if !NODES[current].directory {
                return Err(NOT_DIR);
            }
            crate::access::check(&stat_node(current)?, 1)?;
            current = NODES
                .iter()
                .position(|node| {
                    node.used
                        && node.parent == current
                        && &node.name[..node.name_len] == part.as_bytes()
                })
                .ok_or(NOT_FOUND)?;
        }
    }
    Ok(current)
}

pub fn create(path: &str, directory: bool) -> Result<usize, i64> {
    validate(path)?;
    if path.starts_with("/data/") {
        crate::access::check(&stat_node(0)?, 1)?;
        return crate::storage::create(path, directory).map(|index| MAX_NODES + index);
    }
    match lookup(path) {
        Ok(_) => return Err(EXISTS),
        Err(NOT_FOUND) => {}
        Err(error) => return Err(error),
    }
    let (parent, name) = path.rsplit_once('/').ok_or(INVALID)?;
    let parent = lookup(if parent.is_empty() { "/" } else { parent })?;
    unsafe {
        if !NODES[parent].directory {
            return Err(NOT_DIR);
        }
        crate::access::check(&stat_node(parent)?, 3)?;
        let index = NODES.iter().position(|node| !node.used).ok_or(NO_MEMORY)?;
        let node = &mut NODES[index];
        node.used = true;
        node.directory = directory;
        node.parent = parent;
        node.name[..name.len()].copy_from_slice(name.as_bytes());
        node.name_len = name.len();
        let identity = crate::process::identity();
        node.uid = identity.uid;
        node.gid = identity.gid;
        node.mode = if directory { 0o755 } else { 0o644 };
        Ok(index)
    }
}

pub fn read_dir(path: &str, index: usize) -> Result<Option<DirectoryEntry>, i64> {
    validate(path)?;
    if path == "/data" || path.starts_with("/data/") {
        crate::access::check(&stat_node(0)?, 1)?;
        return crate::storage::read_dir(path, index);
    }
    let parent = lookup(path)?;
    unsafe {
        if !NODES[parent].directory {
            return Err(NOT_DIR);
        }
        crate::access::check(&stat_node(parent)?, 5)?;
        Ok(NODES
            .iter()
            .skip(1)
            .filter(|node| node.used && node.parent == parent)
            .nth(index)
            .map(|node| DirectoryEntry {
                name: node.name,
                kind: u64::from(node.directory),
                size: node.executable.map_or(node.len, |data| data.len()) as u64,
            }))
    }
}

pub fn read(path: &str, output: &mut [u8]) -> Result<usize, i64> {
    validate(path)?;
    if path == "/data" || path.starts_with("/data/") {
        let index = persistent(path)?;
        crate::access::check(&crate::storage::stat(index)?, 4)?;
        return crate::storage::read_at(index, 0, output);
    }
    let index = lookup(path)?;
    crate::access::check(&stat_node(index)?, 4)?;
    unsafe {
        let node = &NODES[index];
        if node.directory {
            return Err(IS_DIR);
        }
        let data = node.executable.unwrap_or(&node.data[..node.len]);
        let length = output.len().min(data.len());
        output[..length].copy_from_slice(&data[..length]);
        Ok(length)
    }
}

pub enum Executable {
    Embedded(&'static [u8]),
    Disk(usize),
}

impl Executable {
    pub fn len(&self) -> Result<usize, i64> {
        match self {
            Self::Embedded(bytes) => Ok(bytes.len()),
            Self::Disk(index) => crate::storage::size(*index),
        }
    }

    pub fn read(&self, offset: usize, output: &mut [u8]) -> Result<(), i64> {
        let end = offset.checked_add(output.len()).ok_or(INVALID)?;
        if end > self.len()? {
            return Err(INVALID);
        }
        match self {
            Self::Embedded(bytes) => output.copy_from_slice(&bytes[offset..end]),
            Self::Disk(index) => {
                if crate::storage::read_at(*index, offset, output)? != output.len() {
                    return Err(INVALID);
                }
            }
        }
        Ok(())
    }
}

pub fn executable(path: &str) -> Result<Executable, i64> {
    validate(path)?;
    if path == "/data" || path.starts_with("/data/") {
        let index = persistent(path)?;
        crate::access::check(&crate::storage::stat(index)?, 1)?;
        crate::storage::size(index)?;
        return Ok(Executable::Disk(index));
    }
    let index = lookup(path)?;
    crate::access::check(&stat_node(index)?, 1)?;
    unsafe {
        NODES[index]
            .executable
            .map(Executable::Embedded)
            .ok_or(INVALID)
    }
}

pub fn capacity(index: usize) -> Result<usize, i64> {
    size(index)?;
    if index >= MAX_NODES {
        crate::storage::capacity()
    } else {
        Ok(FILE_CAPACITY.max(size(index)?))
    }
}

pub fn path_capacity(path: &str) -> Result<usize, i64> {
    match stat(path) {
        Ok(stat) => capacity(stat.node as usize),
        Err(NOT_FOUND) => {
            let (parent, _) = path.rsplit_once('/').ok_or(INVALID)?;
            let parent = stat(if parent.is_empty() { "/" } else { parent })?;
            if parent.kind != 1 {
                return Err(NOT_DIR);
            }
            if parent.node >= MAX_NODES as u64 {
                crate::storage::capacity()
            } else {
                Ok(FILE_CAPACITY)
            }
        }
        Err(error) => Err(error),
    }
}

pub fn write(path: &str, data: &[u8]) -> Result<(), i64> {
    if data.len() > FILE_CAPACITY {
        return Err(TOO_LARGE);
    }
    validate(path)?;
    if path == "/data" || path.starts_with("/data/") {
        let index = persistent(path)?;
        crate::access::check(&crate::storage::stat(index)?, 2)?;
        return crate::storage::write(index, data);
    }
    let index = lookup(path)?;
    crate::access::check(&stat_node(index)?, 2)?;
    unsafe {
        let node = &mut NODES[index];
        if node.directory {
            return Err(IS_DIR);
        }
        if node.executable.is_some() {
            return Err(READ_ONLY);
        }
        node.data[..data.len()].copy_from_slice(data);
        node.len = data.len();
    }
    Ok(())
}

pub fn open(path: &str, flags: u64) -> Result<usize, i64> {
    use minik_abi::*;
    if flags & !(OPEN_READ | OPEN_WRITE | OPEN_CREATE | OPEN_TRUNCATE | OPEN_APPEND) != 0
        || flags & (OPEN_READ | OPEN_WRITE) == 0
        || (flags & (OPEN_CREATE | OPEN_TRUNCATE | OPEN_APPEND) != 0 && flags & OPEN_WRITE == 0)
    {
        return Err(INVALID);
    }
    validate(path)?;
    if path == "/data" || path.starts_with("/data/") {
        crate::access::check(&stat_node(0)?, 1)?;
        let index = match crate::storage::lookup(path) {
            Err(NOT_FOUND) if flags & OPEN_CREATE != 0 => crate::storage::create(path, false)?,
            other => other?,
        };
        crate::access::check(
            &crate::storage::stat(index)?,
            (if flags & OPEN_READ != 0 { 4 } else { 0 })
                | (if flags & OPEN_WRITE != 0 { 2 } else { 0 }),
        )?;
        crate::storage::size(index)?;
        if flags & OPEN_WRITE != 0 {
            crate::storage::writable()?;
        }
        if flags & OPEN_TRUNCATE != 0 {
            crate::storage::write(index, &[])?;
        }
        return Ok(MAX_NODES + index);
    }
    let index = match lookup(path) {
        Err(NOT_FOUND) if flags & OPEN_CREATE != 0 => create(path, false)?,
        other => other?,
    };
    crate::access::check(
        &stat_node(index)?,
        (if flags & OPEN_READ != 0 { 4 } else { 0 })
            | (if flags & OPEN_WRITE != 0 { 2 } else { 0 }),
    )?;
    unsafe {
        let node = &mut NODES[index];
        if node.directory {
            return Err(IS_DIR);
        }
        if flags & OPEN_WRITE != 0 && node.executable.is_some() {
            return Err(READ_ONLY);
        }
        if flags & OPEN_TRUNCATE != 0 {
            node.len = 0;
        }
    }
    Ok(index)
}

fn persistent(path: &str) -> Result<usize, i64> {
    crate::access::check(&stat_node(0)?, 1)?;
    crate::storage::lookup(path)
}

pub fn stat(path: &str) -> Result<FileStat, i64> {
    validate(path)?;
    if path == "/data" || path.starts_with("/data/") {
        crate::storage::stat(persistent(path)?)
    } else {
        stat_node(lookup(path)?)
    }
}

pub fn stat_node(index: usize) -> Result<FileStat, i64> {
    if index >= MAX_NODES {
        return crate::storage::stat(index - MAX_NODES);
    }
    unsafe {
        let node = NODES.get(index).filter(|n| n.used).ok_or(NOT_FOUND)?;
        Ok(FileStat {
            node: index as u64,
            size: node.executable.map_or(node.len, |d| d.len()) as u64,
            kind: u64::from(node.directory),
            uid: node.uid,
            gid: node.gid,
            mode: node.mode,
        })
    }
}

pub fn chmod(path: &str, mode: u64) -> Result<(), i64> {
    crate::access::mode(mode)?;
    let stat = stat(path)?;
    crate::access::owner(&stat)?;
    if stat.node >= MAX_NODES as u64 {
        crate::storage::metadata(
            stat.node as usize - MAX_NODES,
            Identity {
                uid: stat.uid,
                gid: stat.gid,
            },
            mode,
        )
    } else {
        unsafe { NODES[stat.node as usize].mode = mode };
        Ok(())
    }
}

pub fn chown(path: &str, identity: Identity) -> Result<(), i64> {
    crate::access::admin()?;
    let stat = stat(path)?;
    if stat.node >= MAX_NODES as u64 {
        crate::storage::metadata(stat.node as usize - MAX_NODES, identity, stat.mode)
    } else {
        unsafe {
            let node = &mut NODES[stat.node as usize];
            node.uid = identity.uid;
            node.gid = identity.gid;
        }
        Ok(())
    }
}

pub fn size(index: usize) -> Result<usize, i64> {
    if index >= MAX_NODES {
        return crate::storage::size(index - MAX_NODES);
    }
    unsafe {
        let node = NODES.get(index).filter(|node| node.used).ok_or(NOT_FOUND)?;
        if node.directory {
            return Err(IS_DIR);
        }
        Ok(node.executable.map_or(node.len, |data| data.len()))
    }
}

pub fn read_at(index: usize, offset: usize, output: &mut [u8]) -> Result<usize, i64> {
    if index >= MAX_NODES {
        return crate::storage::read_at(index - MAX_NODES, offset, output);
    }
    unsafe {
        let node = NODES.get(index).filter(|node| node.used).ok_or(NOT_FOUND)?;
        if node.directory {
            return Err(IS_DIR);
        }
        let data = node.executable.unwrap_or(&node.data[..node.len]);
        let start = offset.min(data.len());
        let len = output.len().min(data.len() - start);
        output[..len].copy_from_slice(&data[start..start + len]);
        Ok(len)
    }
}

pub fn write_at(index: usize, offset: usize, data: &[u8]) -> Result<usize, i64> {
    if index >= MAX_NODES {
        return crate::storage::write_at(index - MAX_NODES, offset, data);
    }
    unsafe {
        let node = NODES
            .get_mut(index)
            .filter(|node| node.used)
            .ok_or(NOT_FOUND)?;
        if node.directory {
            return Err(IS_DIR);
        }
        if node.executable.is_some() {
            return Err(READ_ONLY);
        }
        if data.is_empty() {
            return Ok(0);
        }
        if offset >= FILE_CAPACITY {
            return Err(TOO_LARGE);
        }
        let len = data.len().min(FILE_CAPACITY - offset);
        if offset > node.len {
            node.data[node.len..offset].fill(0);
        }
        node.data[offset..offset + len].copy_from_slice(&data[..len]);
        node.len = node.len.max(offset + len);
        Ok(len)
    }
}
