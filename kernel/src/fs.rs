use minik_abi::{
    DirectoryEntry, EXISTS, FILE_CAPACITY, INVALID, IS_DIR, MAX_PATH, NOT_DIR, NOT_FOUND,
    NO_MEMORY, READ_ONLY, TOO_LARGE,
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
    };
}

static mut NODES: [Node; MAX_NODES] = [const { Node::EMPTY }; MAX_NODES];

pub fn init() {
    unsafe {
        NODES[0].used = true;
        NODES[0].directory = true;
    }
    create("/bin", true).expect("create /bin");
    create("/etc", true).expect("create /etc");
    create("/tmp", true).expect("create /tmp");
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
    executable!("wc");
    executable!("head");
    executable!("tail");
    executable!("grep");
    executable!("free");
    executable!("disk");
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
        let index = NODES.iter().position(|node| !node.used).ok_or(NO_MEMORY)?;
        let node = &mut NODES[index];
        node.used = true;
        node.directory = directory;
        node.parent = parent;
        node.name[..name.len()].copy_from_slice(name.as_bytes());
        node.name_len = name.len();
        Ok(index)
    }
}

pub fn read_dir(path: &str, index: usize) -> Result<Option<DirectoryEntry>, i64> {
    validate(path)?;
    if path == "/data" || path.starts_with("/data/") {
        return crate::storage::read_dir(path, index);
    }
    let parent = lookup(path)?;
    unsafe {
        if !NODES[parent].directory {
            return Err(NOT_DIR);
        }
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
        return crate::storage::read_at(crate::storage::lookup(path)?, 0, output);
    }
    let index = lookup(path)?;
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

pub fn executable(path: &str) -> Result<&'static [u8], i64> {
    validate(path)?;
    if path == "/data" || path.starts_with("/data/") {
        crate::storage::lookup(path)?;
        return Err(INVALID);
    }
    let index = lookup(path)?;
    unsafe { NODES[index].executable.ok_or(INVALID) }
}

pub fn write(path: &str, data: &[u8]) -> Result<(), i64> {
    if data.len() > FILE_CAPACITY {
        return Err(TOO_LARGE);
    }
    validate(path)?;
    if path == "/data" || path.starts_with("/data/") {
        return crate::storage::write(crate::storage::lookup(path)?, data);
    }
    let index = lookup(path)?;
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
        let index = match crate::storage::lookup(path) {
            Err(NOT_FOUND) if flags & OPEN_CREATE != 0 => crate::storage::create(path, false)?,
            other => other?,
        };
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
