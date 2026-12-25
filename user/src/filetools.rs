use crate::*;

pub const STREAM: usize = 4096;
pub const ARCHIVE_LIMIT: usize = 2 * 1024 * 1024;
pub const MEMBERS: usize = 32;
pub const DEPTH: usize = 16;

#[derive(Clone, Copy)]
pub struct Path {
    bytes: [u8; MAX_PATH],
    len: usize,
}

impl Path {
    pub const EMPTY: Self = Self {
        bytes: [0; MAX_PATH],
        len: 0,
    };
    pub fn new(text: &str) -> Result<Self> {
        if text.is_empty() || text.len() > MAX_PATH {
            return Err(TOO_LARGE);
        }
        let mut path = Self::EMPTY;
        path.bytes[..text.len()].copy_from_slice(text.as_bytes());
        path.len = text.len();
        Ok(path)
    }
    pub fn text(&self) -> &str {
        // Only validated UTF-8 is stored.
        core::str::from_utf8(&self.bytes[..self.len]).unwrap()
    }
    pub fn child(&self, name: &str) -> Result<Self> {
        let mut buffer = [0; MAX_PATH];
        Self::new(joined(self.text(), name, &mut buffer)?)
    }
}

pub fn canonical(cwd: &str, path: &str) -> Result<Path> {
    let full = if path.starts_with('/') {
        Path::new(path)?
    } else {
        Path::new(cwd)?.child(path)?
    };
    let mut result = Path::new("/")?;
    for component in full.text().split('/') {
        match component {
            "" | "." => {}
            ".." => {
                let parent = result.text().rfind('/').ok_or(INVALID)?;
                result.len = parent.max(1);
            }
            name => {
                if name.len() > 47 {
                    return Err(TOO_LARGE);
                }
                result = result.child(name)?;
            }
        }
    }
    Ok(result)
}

pub fn within(path: &str, parent: &str) -> bool {
    path == parent
        || parent == "/"
        || path
            .strip_prefix(parent)
            .is_some_and(|s| s.starts_with('/'))
}

#[cfg(not(test))]
#[derive(Clone, Copy)]
pub struct Entry {
    pub source: Path,
    pub name: Path,
    pub node: u64,
    pub size: usize,
    pub directory: bool,
    depth: usize,
}

#[cfg(not(test))]
impl Entry {
    const EMPTY: Self = Self {
        source: Path::EMPTY,
        name: Path::EMPTY,
        node: 0,
        size: 0,
        directory: false,
        depth: 0,
    };
}

#[cfg(not(test))]
pub struct Tree {
    pub entries: [Entry; MEMBERS],
    pub len: usize,
}

#[cfg(not(test))]
impl Default for Tree {
    fn default() -> Self {
        Self {
            entries: [Entry::EMPTY; MEMBERS],
            len: 0,
        }
    }
}

#[cfg(not(test))]
impl Tree {
    fn push(&mut self, source: Path, name: Path, depth: usize) -> Result<()> {
        if self.len == MEMBERS || depth > DEPTH {
            return Err(TOO_LARGE);
        }
        let mut stat = control::stat(source.text())?;
        if stat.kind == 0 {
            let fd = open(source.text(), OPEN_READ)?;
            let opened = regular(fd)?;
            close(fd)?;
            if opened.node != stat.node {
                return Err(INVALID);
            }
            stat = opened;
        }
        if stat.kind > 1 {
            return Err(INVALID);
        }
        if self.entries[..self.len]
            .iter()
            .any(|e| e.name.text() == name.text() || e.node == stat.node)
        {
            return Err(EXISTS);
        }
        self.entries[self.len] = Entry {
            source,
            name,
            node: stat.node,
            size: usize::try_from(stat.size).map_err(|_| TOO_LARGE)?,
            directory: stat.kind == 1,
            depth,
        };
        self.len += 1;
        Ok(())
    }

    pub fn add(&mut self, source: &str, name: &str) -> Result<()> {
        let start = self.len;
        self.push(Path::new(source)?, Path::new(name)?, 0)?;
        let mut at = start;
        while at < self.len {
            let entry = self.entries[at];
            if entry.directory {
                let mut index = 0;
                while let Some(child) = read_dir(entry.source.text(), index)? {
                    let name = crate::name(&child.name)?;
                    self.push(
                        entry.source.child(name)?,
                        entry.name.child(name)?,
                        entry.depth + 1,
                    )?;
                    index += 1;
                }
            }
            at += 1;
        }
        Ok(())
    }
}

#[cfg(not(test))]
pub fn copy_entry(entry: &Entry, target: &str) -> Result<()> {
    absent(target)?;
    if entry.directory {
        let stat = control::stat(entry.source.text())?;
        if stat.node != entry.node || stat.kind != 1 {
            return Err(INVALID);
        }
        read_dir(entry.source.text(), 0)?;
        return create(target, true);
    }
    let fd = open(entry.source.text(), OPEN_READ)?;
    let stat = regular(fd)?;
    if stat.node != entry.node
        || stat.kind != u64::from(entry.directory)
        || (!entry.directory && stat.size != entry.size as u64)
    {
        return Err(INVALID);
    }
    if entry.size > file_limit(target)? {
        return Err(TOO_LARGE);
    }
    let output = open(target, OPEN_WRITE | OPEN_CREATE)?;
    let dest = regular(output)?;
    if dest.node == entry.node || dest.size != 0 {
        return Err(EXISTS);
    }
    copy_exact(fd, output, entry.size)?;
    close(output)?;
    close(fd)
}

// The host rule harness links this module without the syscall runtime.
#[cfg(not(test))]
pub fn absent(path: &str) -> Result<()> {
    match control::stat(path) {
        Ok(_) => Err(EXISTS),
        Err(NOT_FOUND) => Ok(()),
        Err(e) => Err(e),
    }
}

#[cfg(not(test))]
pub fn regular(fd: u64) -> Result<FileStat> {
    let stat = control::fstat(fd)?;
    if stat.kind != 0 {
        return Err(IS_DIR);
    }
    Ok(stat)
}

#[cfg(not(test))]
pub fn copy_exact(input: u64, output: u64, mut size: usize) -> Result<()> {
    let mut buffer = [0; STREAM];
    while size != 0 {
        let count = size.min(buffer.len());
        let n = read(input, &mut buffer[..count])?;
        if n == 0 {
            return Err(INVALID);
        }
        write_all(output, &buffer[..n])?;
        size -= n;
    }
    Ok(())
}

#[cfg(not(test))]
pub fn read_exact(fd: u64, mut buffer: &mut [u8]) -> Result<()> {
    while !buffer.is_empty() {
        let n = read(fd, buffer)?;
        if n == 0 {
            return Err(INVALID);
        }
        buffer = &mut buffer[n..];
    }
    Ok(())
}

pub fn joined<'a>(parent: &str, child: &str, buffer: &'a mut [u8; MAX_PATH]) -> Result<&'a str> {
    let separator = !parent.ends_with('/');
    let len = parent.len() + usize::from(separator) + child.len();
    if len > buffer.len() {
        return Err(TOO_LARGE);
    }
    buffer[..parent.len()].copy_from_slice(parent.as_bytes());
    let mut at = parent.len();
    if separator {
        buffer[at] = b'/';
        at += 1;
    }
    buffer[at..len].copy_from_slice(child.as_bytes());
    core::str::from_utf8(&buffer[..len]).map_err(|_| INVALID)
}

pub fn member_name(name: &str) -> Result<()> {
    if name.is_empty()
        || name.len() > 99
        || name.bytes().filter(|b| *b == b'/').count() > DEPTH
        || name.split('/').any(|part| {
            part.is_empty()
                || part.len() >= 48
                || part == "."
                || part == ".."
                || !part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        })
    {
        return Err(INVALID);
    }
    Ok(())
}

fn octal(bytes: &[u8]) -> Result<usize> {
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    if bytes[end..].iter().any(|b| *b != 0 && *b != b' ') {
        return Err(INVALID);
    }
    let value = core::str::from_utf8(&bytes[..end])
        .map_err(|_| INVALID)?
        .trim();
    if value.is_empty() || !value.bytes().all(|b| (b'0'..=b'7').contains(&b)) {
        return Err(INVALID);
    }
    usize::from_str_radix(value, 8).map_err(|_| TOO_LARGE)
}

fn put_octal(bytes: &mut [u8], mut value: usize) -> Result<()> {
    bytes.fill(b'0');
    let last = bytes.len() - 1;
    bytes[last] = 0;
    for b in bytes[..last].iter_mut().rev() {
        *b = b'0' + (value & 7) as u8;
        value >>= 3;
    }
    if value != 0 {
        return Err(TOO_LARGE);
    }
    Ok(())
}

pub fn header(name: &str, size: usize) -> Result<[u8; 512]> {
    typed_header(name, size, false)
}

pub fn typed_header(name: &str, size: usize, directory: bool) -> Result<[u8; 512]> {
    member_name(name)?;
    if directory && size != 0 {
        return Err(INVALID);
    }
    let mut h = [0; 512];
    h[..name.len()].copy_from_slice(name.as_bytes());
    put_octal(&mut h[100..108], if directory { 0o755 } else { 0o644 })?;
    put_octal(&mut h[108..116], 0)?;
    put_octal(&mut h[116..124], 0)?;
    put_octal(&mut h[124..136], size)?;
    put_octal(&mut h[136..148], 0)?;
    h[148..156].fill(b' ');
    h[156] = if directory { b'5' } else { b'0' };
    h[257..263].copy_from_slice(b"ustar\0");
    h[263..265].copy_from_slice(b"00");
    let sum = h.iter().map(|b| *b as usize).sum();
    put_octal(&mut h[148..155], sum)?;
    h[155] = b' ';
    Ok(h)
}

pub fn parse_header(h: &[u8; 512]) -> Result<(&str, usize)> {
    let checksum = octal(&h[148..156])?;
    let sum: usize = h
        .iter()
        .enumerate()
        .map(|(i, b)| {
            if (148..156).contains(&i) {
                b' ' as usize
            } else {
                *b as usize
            }
        })
        .sum();
    if checksum != sum
        || &h[257..263] != b"ustar\0"
        || &h[263..265] != b"00"
        || ![b'0', 0, b'5'].contains(&h[156])
        || h[157..257].iter().any(|b| *b != 0)
        || h[345..512].iter().any(|b| *b != 0)
    {
        return Err(INVALID);
    }
    let end = h[..100].iter().position(|b| *b == 0).ok_or(INVALID)?;
    if h[end..100].iter().any(|b| *b != 0) {
        return Err(INVALID);
    }
    let raw = core::str::from_utf8(&h[..end]).map_err(|_| INVALID)?;
    let name = if h[156] == b'5' {
        raw.strip_suffix('/').unwrap_or(raw)
    } else {
        raw
    };
    member_name(name)?;
    let size = octal(&h[124..136])?;
    if size > ARCHIVE_LIMIT {
        return Err(TOO_LARGE);
    }
    if h[156] == b'5' && size != 0 {
        return Err(INVALID);
    }
    Ok((name, size))
}

pub fn check_member(seen: &[Path], directories: &[bool], name: &str) -> Result<()> {
    member_name(name)?;
    if seen.iter().any(|p| p.text() == name) {
        return Err(EXISTS);
    }
    if let Some((parent, _)) = name.rsplit_once('/') {
        if !seen
            .iter()
            .zip(directories)
            .any(|(p, d)| p.text() == parent && *d)
        {
            return Err(INVALID);
        }
    }
    Ok(())
}

pub fn glob_match(pattern: &str, name: &str) -> bool {
    let (p, n) = (pattern.as_bytes(), name.as_bytes());
    let (mut i, mut j, mut star, mut restart) = (0, 0, None, 0);
    while j < n.len() {
        if i < p.len() && (p[i] == b'?' || p[i] == n[j]) {
            i += 1;
            j += 1;
        } else if i < p.len() && p[i] == b'*' {
            star = Some(i);
            i += 1;
            restart = j;
        } else if let Some(s) = star {
            restart += 1;
            j = restart;
            i = s + 1;
        } else {
            return false;
        }
    }
    while i < p.len() && p[i] == b'*' {
        i += 1;
    }
    i == p.len()
}

#[cfg(not(test))]
pub struct Lines {
    fd: u64,
    buffer: [u8; 512],
    at: usize,
    end: usize,
    remaining: u64,
}

#[cfg(not(test))]
impl Lines {
    pub fn open(path: &str) -> Result<Self> {
        let fd = open(path, OPEN_READ)?;
        let remaining = regular(fd)?.size;
        Ok(Self {
            fd,
            buffer: [0; 512],
            at: 0,
            end: 0,
            remaining,
        })
    }
    pub fn next(&mut self, line: &mut [u8; STREAM]) -> Result<usize> {
        let mut len = 0;
        loop {
            if self.at == self.end {
                if self.remaining == 0 {
                    return Ok(len);
                }
                let count = self.remaining.min(self.buffer.len() as u64) as usize;
                self.end = read(self.fd, &mut self.buffer[..count])?;
                if self.end == 0 {
                    return Err(INVALID);
                }
                self.remaining -= self.end as u64;
                self.at = 0;
            }
            let byte = self.buffer[self.at];
            if len == line.len() {
                return Err(TOO_LARGE);
            }
            if byte == 0 {
                return Err(INVALID);
            }
            self.at += 1;
            line[len] = byte;
            len += 1;
            if byte == b'\n' {
                return Ok(len);
            }
        }
    }
    pub fn close(self) -> Result<()> {
        close(self.fd)
    }
}

pub fn padded(size: usize) -> Result<usize> {
    size.checked_add(511)
        .map(|n| n / 512 * 512)
        .ok_or(TOO_LARGE)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn checksum(h: &mut [u8; 512]) {
        h[148..156].fill(b' ');
        let sum = h.iter().map(|b| *b as usize).sum();
        put_octal(&mut h[148..155], sum).unwrap();
        h[155] = b' ';
    }
    #[test]
    fn archive_validation() {
        let h = header("binary.dat", 12345).unwrap();
        assert_eq!(parse_header(&h).unwrap(), ("binary.dat", 12345));
        let mut broken = h;
        broken[10] ^= 1;
        assert!(parse_header(&broken).is_err());
        for name in ["../escape", "/absolute", ".", "..", "a//b", "a\\b", ""] {
            assert!(header(name, 0).is_err());
        }

        assert!(padded(usize::MAX).is_err());
        assert_eq!(padded(513).unwrap(), 1024);
        for field in [156, 157, 345] {
            let mut bad = h;
            bad[field] = b'2';
            checksum(&mut bad);
            assert!(parse_header(&bad).is_err());
        }
    }
    #[test]
    fn hostile_headers() {
        for name in [
            "../escape",
            "/absolute",
            "a/../b",
            "a\\b",
            ".",
            "..",
            "a\x1b",
        ] {
            let mut h = header("safe", 0).unwrap();
            h[..100].fill(0);
            h[..name.len()].copy_from_slice(name.as_bytes());
            checksum(&mut h);
            assert!(parse_header(&h).is_err());
        }
        for bytes in [
            *b"77777777777\0",
            *b"00000000008\0",
            *b"00000000001x",
            [0x80; 12],
        ] {
            let mut h = header("safe", 0).unwrap();
            h[124..136].copy_from_slice(&bytes);
            checksum(&mut h);
            assert!(parse_header(&h).is_err());
        }
        let mut h = header("safe", ARCHIVE_LIMIT + 1).unwrap();
        assert!(parse_header(&h).is_err());
        h = header("safe", 0).unwrap();
        h[263] = b'1';
        checksum(&mut h);
        assert!(parse_header(&h).is_err());
    }
    #[test]
    fn path_bounds() {
        let mut buffer = [0; MAX_PATH];
        assert_eq!(joined("/", "file", &mut buffer).unwrap(), "/file");
        assert_eq!(joined(".", "file", &mut buffer).unwrap(), "./file");
        let parent = "x".repeat(MAX_PATH - 2);
        assert_eq!(joined(&parent, "y", &mut buffer).unwrap().len(), MAX_PATH);
        assert!(joined(&parent, "yy", &mut buffer).is_err());
    }
    #[test]
    fn nested_members_and_types() {
        for name in ["tree", "tree/sub", "tree/sub/file"] {
            assert_eq!(parse_header(&header(name, 7).unwrap()).unwrap(), (name, 7));
        }
        assert!(typed_header("tree", 1, true).is_err());
        let mut h = typed_header("tree", 0, true).unwrap();
        assert_eq!(parse_header(&h).unwrap(), ("tree", 0));
        h[4] = b'/';
        checksum(&mut h);
        assert_eq!(parse_header(&h).unwrap(), ("tree", 0));
        let mut oversized_directory = header("tree", 1).unwrap();
        oversized_directory[156] = b'5';
        checksum(&mut oversized_directory);
        assert!(parse_header(&oversized_directory).is_err());
        for name in ["a/", "a//b", "a/./b", "a/../b", "/a", &"a".repeat(48)] {
            assert!(member_name(name).is_err());
        }
        assert!(member_name(&vec!["x"; DEPTH + 2].join("/")).is_err());
        let mut seen = [Path::new("tree").unwrap(), Path::new("tree/sub").unwrap()];
        assert!(check_member(&seen, &[true, true], "tree/sub/file").is_ok());
        assert!(check_member(&seen, &[true, false], "tree/sub/file").is_err());
        assert!(check_member(&seen, &[true, true], "tree/sub").is_err());
        assert!(check_member(&seen, &[true, true], "missing/file").is_err());
        seen[1] = Path::new("tree/file").unwrap();
        assert!(check_member(&seen, &[true, false], "tree/file/sub").is_err());
    }
    #[test]
    fn ancestry_and_globs() {
        let root = canonical("/tmp", "./tree/").unwrap();
        for path in ["tree/sub", "/tmp/tree/./sub", "/tmp/tree/other/../sub"] {
            assert!(within(canonical("/tmp", path).unwrap().text(), root.text()));
        }
        assert!(!within("/tmp/tree2", root.text()));
        assert_eq!(
            canonical("/tmp/sub", "../../data/new").unwrap().text(),
            "/data/new"
        );
        assert_eq!(canonical("/", "../../../").unwrap().text(), "/");
        for (pattern, name, matches) in [
            ("*.txt", "note.txt", true),
            ("*.txt", "note.bin", false),
            ("a?c", "abc", true),
            ("a?c", "ac", false),
            ("a*b*c", "abbbbcc", true),
            ("a*b", "ac", false),
            ("*", "", true),
            ("", "x", false),
            ("***a", "a", true),
        ] {
            assert_eq!(glob_match(pattern, name), matches);
        }
    }
}
