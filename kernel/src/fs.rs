use minik_abi::{
    DirectoryEntry, FileStat, Identity, EXISTS, FILE_CAPACITY, INVALID, IS_DIR, MAX_PATH, NOT_DIR,
    NOT_FOUND, NO_MEMORY, READ_ONLY, TOO_LARGE,
};

const MAX_NODES: usize = 64;

struct Node {
    used: bool,
    linked: bool,
    refs: usize,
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
        linked: false,
        refs: 0,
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

pub fn retain(index: usize) {
    if index >= MAX_NODES {
        crate::storage::retain(index - MAX_NODES);
    } else {
        unsafe {
            assert!(NODES[index].used);
            NODES[index].refs += 1;
        }
    }
}

pub fn release(index: usize) {
    if index >= MAX_NODES {
        crate::storage::release(index - MAX_NODES);
    } else {
        unsafe {
            let node = &mut NODES[index];
            assert!(node.refs != 0);
            node.refs -= 1;
            if node.refs == 0 && !node.linked {
                *node = Node::EMPTY;
            }
        }
    }
}

pub async fn node_path(index: usize, output: &mut [u8; MAX_PATH]) -> Result<usize, i64> {
    if index >= MAX_NODES {
        return crate::storage::node_path(index - MAX_NODES, output).await;
    }
    let mut start = MAX_PATH;
    let mut current = index;
    unsafe {
        for _ in 0..MAX_NODES {
            let node = NODES.get(current).filter(|n| n.linked).ok_or(NOT_FOUND)?;
            if current == 0 {
                if start == MAX_PATH {
                    start -= 1;
                    output[start] = b'/';
                }
                let len = MAX_PATH - start;
                output.copy_within(start.., 0);
                return Ok(len);
            }
            start = start.checked_sub(node.name_len + 1).ok_or(TOO_LARGE)?;
            output[start] = b'/';
            output[start + 1..start + 1 + node.name_len]
                .copy_from_slice(&node.name[..node.name_len]);
            current = node.parent;
        }
    }
    Err(INVALID)
}

pub async fn resolve(
    path: &str,
    cwd: usize,
    root: usize,
    output: &mut [u8; MAX_PATH],
) -> Result<usize, i64> {
    if path.is_empty() || path.len() > MAX_PATH || path.as_bytes().contains(&0) {
        return Err(INVALID);
    }
    if path.starts_with('/') && !crate::process::jailed() {
        validate(path)?;
    }
    let mut root_path = [0; MAX_PATH];
    let root_len = node_path(root, &mut root_path).await?;
    let mut len = if path.starts_with('/') {
        output[..root_len].copy_from_slice(&root_path[..root_len]);
        root_len
    } else {
        node_path(cwd, output).await?
    };
    if root != 0
        && (len < root_len
            || output[..root_len] != root_path[..root_len]
            || len > root_len && output[root_len] != b'/')
    {
        return Err(minik_abi::PERMISSION);
    }
    for part in path.split('/').filter(|p| !p.is_empty()) {
        let parent = core::str::from_utf8(&output[..len]).map_err(|_| INVALID)?;
        let metadata = stat(parent).await?;
        if metadata.kind != 1 {
            return Err(NOT_DIR);
        }
        crate::access::check(&metadata, 1)?;
        if part != ".." || len > root_len {
            advance(output, &mut len, part)?;
        }
    }
    if path.ends_with('/') {
        let target = stat(core::str::from_utf8(&output[..len]).map_err(|_| INVALID)?).await?;
        if target.kind != 1 {
            return Err(NOT_DIR);
        }
    }
    Ok(len)
}

fn advance(output: &mut [u8; MAX_PATH], len: &mut usize, part: &str) -> Result<(), i64> {
    match part {
        "." => {}
        ".." => {
            *len = output[..*len]
                .iter()
                .rposition(|&b| b == b'/')
                .unwrap_or(0)
                .max(1);
        }
        _ => {
            if part.len() >= 48 {
                return Err(INVALID);
            }
            let separator = usize::from(*len != 1);
            let end = *len + separator + part.len();
            if end > MAX_PATH {
                return Err(TOO_LARGE);
            }
            if separator != 0 {
                output[*len] = b'/';
            }
            output[*len + separator..end].copy_from_slice(part.as_bytes());
            *len = end;
        }
    }
    Ok(())
}

pub async fn namespace(path: &str, cwd: usize) -> Result<Option<crate::storage::Lease>, i64> {
    if path.is_empty() || path.len() > MAX_PATH || path.as_bytes().contains(&0) {
        return Err(INVALID);
    }
    if path.starts_with('/') && !crate::process::jailed() {
        validate(path)?;
        return Ok(if path == "/data" || path.starts_with("/data/") {
            Some(crate::storage::lease().await)
        } else {
            None
        });
    }
    if !path.starts_with('/') && cwd >= MAX_NODES {
        return Ok(Some(crate::storage::lease().await));
    }
    // RAM cwd reconstruction and this lexical preview never suspend. Acquire the
    // disk lease only if actual resolution traverses the persistent mount.
    let mut output = [0; MAX_PATH];
    let mut len = if path.starts_with('/') {
        output[0] = b'/';
        1
    } else {
        node_path(cwd, &mut output).await?
    };
    for part in path.split('/').filter(|p| !p.is_empty()) {
        advance(&mut output, &mut len, part)?;
        if &output[..len] == b"/data" || output[..len].starts_with(b"/data/") {
            return Ok(Some(crate::storage::lease().await));
        }
    }
    Ok(None)
}

pub async fn unlink(path: &str) -> Result<(), i64> {
    use minik_abi::{BUSY, NOT_EMPTY};
    validate(path)?;
    if path == "/" || path == "/data" {
        return Err(BUSY);
    }
    if path.starts_with("/data/") {
        let _lease = crate::storage::lease().await;
        crate::access::check(&stat_node(0).await?, 1)?;
        return crate::storage::unlink(path).await;
    }
    let index = lookup(path).await?;
    unsafe {
        crate::access::check(&stat_node(NODES[index].parent).await?, 3)?;
        if NODES[index].directory {
            if NODES.iter().any(|n| n.linked && n.parent == index) {
                return Err(NOT_EMPTY);
            }
            if NODES[index].refs != 0 {
                return Err(BUSY);
            }
        }
        NODES[index].linked = false;
        if NODES[index].refs == 0 {
            NODES[index] = Node::EMPTY;
        }
    }
    Ok(())
}

pub async fn rename(old: &str, new: &str) -> Result<(), i64> {
    rename_impl(old, new, false).await
}

pub async fn rename_no_replace(old: &str, new: &str) -> Result<(), i64> {
    rename_impl(old, new, true).await
}

async fn rename_impl(old: &str, new: &str, no_replace: bool) -> Result<(), i64> {
    use minik_abi::{BUSY, CROSS_DEVICE, NOT_EMPTY};
    validate(old)?;
    validate(new)?;
    if old == "/" || new == "/" || old == "/data" || new == "/data" {
        return Err(BUSY);
    }
    if old.starts_with("/data/") != new.starts_with("/data/") {
        return Err(CROSS_DEVICE);
    }
    if old.starts_with("/data/") {
        let _lease = crate::storage::lease().await;
        crate::access::check(&stat_node(0).await?, 1)?;
        return if no_replace {
            crate::storage::rename_no_replace(old, new).await
        } else {
            crate::storage::rename(old, new).await
        };
    }
    let source = lookup(old).await?;
    let (parent, name) = new.rsplit_once('/').ok_or(INVALID)?;
    let parent = lookup(if parent.is_empty() { "/" } else { parent }).await?;
    let target = match lookup(new).await {
        Ok(index) => Some(index),
        Err(NOT_FOUND) => None,
        Err(error) => return Err(error),
    };
    unsafe {
        if !NODES[parent].directory {
            return Err(NOT_DIR);
        }
        crate::access::check(&stat_node(NODES[source].parent).await?, 3)?;
        crate::access::check(&stat_node(parent).await?, 3)?;
        if no_replace && target.is_some() {
            return Err(EXISTS);
        }
        if target == Some(source) {
            return Ok(());
        }
        let mut ancestor = parent;
        loop {
            if ancestor == source {
                return Err(INVALID);
            }
            if ancestor == 0 {
                break;
            }
            ancestor = NODES[ancestor].parent;
        }
        // A moved subtree must remain representable, including descendants.
        for (index, node) in NODES.iter().enumerate().skip(1) {
            if !node.linked {
                continue;
            }
            let mut current = index;
            let mut suffix = 0;
            while current != 0 && current != source {
                suffix += NODES[current].name_len + 1;
                current = NODES[current].parent;
            }
            if current == source && new.len() + suffix > MAX_PATH {
                return Err(TOO_LARGE);
            }
        }
        if let Some(target) = target {
            if NODES[source].directory != NODES[target].directory {
                return Err(if NODES[target].directory {
                    IS_DIR
                } else {
                    NOT_DIR
                });
            }
            if NODES[target].directory {
                if NODES.iter().any(|n| n.linked && n.parent == target) {
                    return Err(NOT_EMPTY);
                }
                if NODES[target].refs != 0 {
                    return Err(BUSY);
                }
            }
            NODES[target].linked = false;
            if NODES[target].refs == 0 {
                NODES[target] = Node::EMPTY;
            }
        }
        let node = &mut NODES[source];
        node.parent = parent;
        node.name.fill(0);
        node.name[..name.len()].copy_from_slice(name.as_bytes());
        node.name_len = name.len();
    }
    Ok(())
}

pub async fn init() {
    unsafe {
        NODES[0].used = true;
        NODES[0].linked = true;
        NODES[0].directory = true;
        NODES[0].mode = 0o755;
    }
    create("/bin", true).await.expect("create /bin");
    create("/etc", true).await.expect("create /etc");
    create("/tmp", true).await.expect("create /tmp");
    chmod("/tmp", 0o777).await.expect("public /tmp");
    create("/data", true).await.expect("reserve /data mount");
    create("/etc/motd", false).await.expect("create motd");
    write(
        "/etc/motd",
        b"Welcome to Minik: our own Rust kernel and user programs.\n",
    )
    .await
    .expect("write motd");

    macro_rules! executable {
        ($name:literal) => {{
            let index = create(concat!("/bin/", $name), false)
                .await
                .expect("create executable");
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
    executable!("top");
    executable!("kill");
    executable!("mem");
    executable!("mkdir");
    executable!("touch");
    executable!("write");
    executable!("halt");
    executable!("fault");
    executable!("probe");
    executable!("ip");
    executable!("usb");
    executable!("linux");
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

async fn lookup(path: &str) -> Result<usize, i64> {
    validate(path)?;
    let mut current = 0;
    for part in path.split('/').filter(|part| !part.is_empty()) {
        unsafe {
            if !NODES[current].directory {
                return Err(NOT_DIR);
            }
            crate::access::check(&stat_node(current).await?, 1)?;
            current = NODES
                .iter()
                .position(|node| {
                    node.linked
                        && node.parent == current
                        && &node.name[..node.name_len] == part.as_bytes()
                })
                .ok_or(NOT_FOUND)?;
        }
    }
    Ok(current)
}

pub async fn create(path: &str, directory: bool) -> Result<usize, i64> {
    create_mode(path, directory, None).await
}

pub async fn create_mode(path: &str, directory: bool, mode: Option<u64>) -> Result<usize, i64> {
    if let Some(mode) = mode {
        crate::access::mode(mode)?;
    }
    validate(path)?;
    if path.starts_with("/data/") {
        crate::access::check(&stat_node(0).await?, 1)?;
        return crate::storage::create_mode(path, directory, mode)
            .await
            .map(|index| MAX_NODES + index);
    }
    match lookup(path).await {
        Ok(_) => return Err(EXISTS),
        Err(NOT_FOUND) => {}
        Err(error) => return Err(error),
    }
    let (parent, name) = path.rsplit_once('/').ok_or(INVALID)?;
    let parent = lookup(if parent.is_empty() { "/" } else { parent }).await?;
    unsafe {
        if !NODES[parent].directory {
            return Err(NOT_DIR);
        }
        crate::access::check(&stat_node(parent).await?, 3)?;
        let index = NODES.iter().position(|node| !node.used).ok_or(NO_MEMORY)?;
        let node = &mut NODES[index];
        *node = Node::EMPTY;
        node.used = true;
        node.linked = true;
        node.directory = directory;
        node.parent = parent;
        node.name[..name.len()].copy_from_slice(name.as_bytes());
        node.name_len = name.len();
        let identity = crate::process::identity();
        node.uid = identity.uid;
        node.gid = identity.gid;
        node.mode = mode.unwrap_or(if directory { 0o755 } else { 0o644 });
        Ok(index)
    }
}

pub async fn read_dir(path: &str, index: usize) -> Result<Option<DirectoryEntry>, i64> {
    validate(path)?;
    if path == "/data" || path.starts_with("/data/") {
        crate::access::check(&stat_node(0).await?, 1)?;
        return crate::storage::read_dir(path, index).await;
    }
    let parent = lookup(path).await?;
    unsafe {
        if !NODES[parent].directory {
            return Err(NOT_DIR);
        }
        crate::access::check(&stat_node(parent).await?, 5)?;
        Ok(NODES
            .iter()
            .skip(1)
            .filter(|node| node.linked && node.parent == parent)
            .nth(index)
            .map(|node| DirectoryEntry {
                name: node.name,
                kind: u64::from(node.directory),
                size: node.executable.map_or(node.len, |data| data.len()) as u64,
            }))
    }
}

pub async fn read(path: &str, output: &mut [u8]) -> Result<usize, i64> {
    validate(path)?;
    if path == "/data" || path.starts_with("/data/") {
        let _lease = crate::storage::lease().await;
        let index = persistent(path).await?;
        crate::access::check(&crate::storage::stat(index).await?, 4)?;
        return crate::storage::read_at(index, 0, output).await;
    }
    let index = lookup(path).await?;
    crate::access::check(&stat_node(index).await?, 4)?;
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
    Embedded {
        index: usize,
        bytes: &'static [u8],
    },
    Disk {
        index: usize,
        _lease: crate::storage::Lease,
    },
}

impl Executable {
    pub fn node(&self) -> usize {
        match self {
            Self::Embedded { index, .. } => *index,
            Self::Disk { index, .. } => MAX_NODES + *index,
        }
    }

    pub fn source(&self) -> u64 {
        match self {
            Self::Embedded { .. } => minik_abi::EXECUTABLE_EMBEDDED,
            Self::Disk { .. } => minik_abi::EXECUTABLE_DISK,
        }
    }

    pub async fn len(&self) -> Result<usize, i64> {
        match self {
            Self::Embedded { bytes, .. } => Ok(bytes.len()),
            Self::Disk { index, .. } => crate::storage::size(*index).await,
        }
    }

    pub async fn read(&self, offset: usize, output: &mut [u8]) -> Result<(), i64> {
        let end = offset.checked_add(output.len()).ok_or(INVALID)?;
        if end > self.len().await? {
            return Err(INVALID);
        }
        match self {
            Self::Embedded { bytes, .. } => output.copy_from_slice(&bytes[offset..end]),
            Self::Disk { index, .. } => {
                if crate::storage::read_at(*index, offset, output).await? != output.len() {
                    return Err(INVALID);
                }
            }
        }
        Ok(())
    }
}

impl Drop for Executable {
    fn drop(&mut self) {
        release(self.node());
    }
}

pub async fn executable(path: &str) -> Result<Executable, i64> {
    validate(path)?;
    if path == "/data" || path.starts_with("/data/") {
        let lease = crate::storage::lease().await;
        let index = persistent(path).await?;
        crate::access::check(&crate::storage::stat(index).await?, 1)?;
        crate::storage::size(index).await?;
        retain(MAX_NODES + index);
        return Ok(Executable::Disk {
            index,
            _lease: lease,
        });
    }
    let index = lookup(path).await?;
    crate::access::check(&stat_node(index).await?, 1)?;
    unsafe {
        let bytes = NODES[index].executable.ok_or(INVALID)?;
        retain(index);
        Ok(Executable::Embedded { index, bytes })
    }
}

pub async fn file_lease(index: usize) -> Option<crate::storage::Lease> {
    if index >= MAX_NODES {
        Some(crate::storage::lease().await)
    } else {
        None
    }
}

pub async fn capacity(index: usize) -> Result<usize, i64> {
    size(index).await?;
    if index >= MAX_NODES {
        crate::storage::capacity().await
    } else {
        Ok(FILE_CAPACITY.max(size(index).await?))
    }
}

pub async fn path_capacity(path: &str) -> Result<usize, i64> {
    match stat(path).await {
        Ok(stat) => capacity(stat.node as usize).await,
        Err(NOT_FOUND) => {
            let (parent, _) = path.rsplit_once('/').ok_or(INVALID)?;
            let parent = stat(if parent.is_empty() { "/" } else { parent }).await?;
            if parent.kind != 1 {
                return Err(NOT_DIR);
            }
            if parent.node >= MAX_NODES as u64 {
                crate::storage::capacity().await
            } else {
                Ok(FILE_CAPACITY)
            }
        }
        Err(error) => Err(error),
    }
}

pub async fn write(path: &str, data: &[u8]) -> Result<(), i64> {
    if data.len() > FILE_CAPACITY {
        return Err(TOO_LARGE);
    }
    validate(path)?;
    if path == "/data" || path.starts_with("/data/") {
        let _lease = crate::storage::lease().await;
        let index = persistent(path).await?;
        crate::access::check(&crate::storage::stat(index).await?, 2)?;
        return crate::storage::write(index, data).await;
    }
    let index = lookup(path).await?;
    crate::access::check(&stat_node(index).await?, 2)?;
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

pub fn open_flags(flags: u64, mode: Option<u64>) -> Result<(), i64> {
    use minik_abi::*;
    if flags
        & !(OPEN_READ
            | OPEN_WRITE
            | OPEN_CREATE
            | OPEN_TRUNCATE
            | OPEN_APPEND
            | OPEN_EXCLUSIVE
            | OPEN_MODE
            | OPEN_DIRECTORY)
        != 0
        || flags & (OPEN_READ | OPEN_WRITE) == 0
        || (flags & (OPEN_EXCLUSIVE | OPEN_MODE) != 0 && flags & OPEN_CREATE == 0)
        || ((flags & OPEN_MODE != 0) != mode.is_some())
        || (flags & OPEN_DIRECTORY != 0 && flags & (OPEN_WRITE | OPEN_TRUNCATE | OPEN_APPEND) != 0)
        || (flags & OPEN_DIRECTORY == 0
            && flags & (OPEN_CREATE | OPEN_TRUNCATE | OPEN_APPEND) != 0
            && flags & OPEN_WRITE == 0)
    {
        return Err(INVALID);
    }
    if let Some(mode) = mode {
        crate::access::mode(mode)?;
    }
    Ok(())
}

fn open_access(stat: &FileStat, flags: u64) -> Result<(), i64> {
    use minik_abi::*;
    crate::access::check(
        stat,
        (if flags & OPEN_READ != 0 { 4 } else { 0 })
            | (if flags & OPEN_WRITE != 0 { 2 } else { 0 }),
    )?;
    if flags & OPEN_DIRECTORY != 0 {
        if stat.kind != 1 {
            return Err(NOT_DIR);
        }
    } else if stat.kind == 1 {
        return Err(IS_DIR);
    }
    Ok(())
}

pub async fn open(path: &str, flags: u64, mode: Option<u64>) -> Result<usize, i64> {
    use minik_abi::*;
    open_flags(flags, mode)?;
    validate(path)?;
    let directory = flags & OPEN_DIRECTORY != 0;
    if path == "/data" || path.starts_with("/data/") {
        let _lease = crate::storage::lease().await;
        crate::access::check(&stat_node(0).await?, 1)?;
        if mode.is_some() {
            crate::storage::mode_supported().await?;
        }
        let (index, created) = match crate::storage::lookup(path).await {
            Ok(_) if flags & OPEN_EXCLUSIVE != 0 => return Err(EXISTS),
            Err(NOT_FOUND) if flags & OPEN_CREATE != 0 => (
                crate::storage::create_mode(path, directory, mode).await?,
                true,
            ),
            other => (other?, false),
        };
        if !created {
            open_access(&crate::storage::stat(index).await?, flags)?;
            if !directory {
                crate::storage::size(index).await?;
            }
            if flags & OPEN_WRITE != 0 {
                crate::storage::writable().await?;
            }
            if flags & OPEN_TRUNCATE != 0 {
                crate::storage::write(index, &[]).await?;
            }
        }
        return Ok(MAX_NODES + index);
    }
    let (index, created) = match lookup(path).await {
        Ok(_) if flags & OPEN_EXCLUSIVE != 0 => return Err(EXISTS),
        Err(NOT_FOUND) if flags & OPEN_CREATE != 0 => {
            (create_mode(path, directory, mode).await?, true)
        }
        other => (other?, false),
    };
    if !created {
        open_access(&stat_node(index).await?, flags)?;
    }
    unsafe {
        let node = &mut NODES[index];
        if flags & OPEN_WRITE != 0 && node.executable.is_some() {
            return Err(READ_ONLY);
        }
        if flags & OPEN_TRUNCATE != 0 {
            node.len = 0;
        }
    }
    Ok(index)
}

async fn persistent(path: &str) -> Result<usize, i64> {
    crate::access::check(&stat_node(0).await?, 1)?;
    crate::storage::lookup(path).await
}

pub async fn stat(path: &str) -> Result<FileStat, i64> {
    validate(path)?;
    if path == "/data" || path.starts_with("/data/") {
        let _lease = crate::storage::lease().await;
        crate::storage::stat(persistent(path).await?).await
    } else {
        stat_node(lookup(path).await?).await
    }
}

pub async fn stat_node(index: usize) -> Result<FileStat, i64> {
    if index >= MAX_NODES {
        return crate::storage::stat(index - MAX_NODES).await;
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

pub async fn chmod(path: &str, mode: u64) -> Result<(), i64> {
    let _lease = if path == "/data" || path.starts_with("/data/") {
        Some(crate::storage::lease().await)
    } else {
        None
    };
    crate::access::mode(mode)?;
    let stat = stat(path).await?;
    crate::access::owner(&stat)?;
    set_mode(stat, mode).await
}

pub async fn chmod_node(node: usize, mode: u64) -> Result<(), i64> {
    crate::access::mode(mode)?;
    let _lease = file_lease(node).await;
    let stat = stat_node(node).await?;
    crate::access::owner(&stat)?;
    if node >= MAX_NODES {
        crate::storage::mode_supported().await?;
    }
    set_mode(stat, mode).await
}

async fn set_mode(stat: FileStat, mode: u64) -> Result<(), i64> {
    if stat.node >= MAX_NODES as u64 {
        crate::storage::metadata(
            stat.node as usize - MAX_NODES,
            Identity {
                uid: stat.uid,
                gid: stat.gid,
            },
            mode,
        )
        .await
    } else {
        unsafe { NODES[stat.node as usize].mode = mode };
        Ok(())
    }
}

pub async fn chown(path: &str, identity: Identity) -> Result<(), i64> {
    let _lease = if path == "/data" || path.starts_with("/data/") {
        Some(crate::storage::lease().await)
    } else {
        None
    };
    crate::access::admin()?;
    let stat = stat(path).await?;
    if stat.node >= MAX_NODES as u64 {
        crate::storage::metadata(stat.node as usize - MAX_NODES, identity, stat.mode).await
    } else {
        unsafe {
            let node = &mut NODES[stat.node as usize];
            node.uid = identity.uid;
            node.gid = identity.gid;
        }
        Ok(())
    }
}

pub async fn size(index: usize) -> Result<usize, i64> {
    if index >= MAX_NODES {
        return crate::storage::size(index - MAX_NODES).await;
    }
    unsafe {
        let node = NODES.get(index).filter(|node| node.used).ok_or(NOT_FOUND)?;
        if node.directory {
            return Err(IS_DIR);
        }
        Ok(node.executable.map_or(node.len, |data| data.len()))
    }
}

pub fn read_granule(index: usize) -> usize {
    if index >= MAX_NODES && crate::storage5::active() {
        crate::storage5::PAYLOAD
    } else {
        4096
    }
}

pub async fn read_at(index: usize, offset: usize, output: &mut [u8]) -> Result<usize, i64> {
    if index >= MAX_NODES {
        return crate::storage::read_at(index - MAX_NODES, offset, output).await;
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

pub async fn truncate(index: usize, length: usize) -> Result<(), i64> {
    let info = stat_node(index).await?;
    crate::access::check(&info, 2)?;
    if index >= MAX_NODES {
        return crate::storage::truncate(index - MAX_NODES, length).await;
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
        if length > FILE_CAPACITY {
            return Err(TOO_LARGE);
        }
        if length > node.len {
            node.data[node.len..length].fill(0);
        }
        node.len = length;
        Ok(())
    }
}

pub async fn sync(index: usize) -> Result<(), i64> {
    size(index).await?;
    if index >= MAX_NODES {
        crate::storage::flush().await
    } else {
        // RAMFS writes are synchronous memory updates with no backing device.
        Ok(())
    }
}
pub async fn write_at(index: usize, offset: usize, data: &[u8]) -> Result<usize, i64> {
    if index >= MAX_NODES {
        return crate::storage::write_at(index - MAX_NODES, offset, data).await;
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
