use crate::*;

pub const STREAM: usize = 4096;
pub const ARCHIVE_LIMIT: usize = 2 * 1024 * 1024;
pub const MEMBERS: usize = 32;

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
        || name.len() >= 48
        || name == "."
        || name == ".."
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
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
    member_name(name)?;
    let mut h = [0; 512];
    h[..name.len()].copy_from_slice(name.as_bytes());
    put_octal(&mut h[100..108], 0o644)?;
    put_octal(&mut h[108..116], 0)?;
    put_octal(&mut h[116..124], 0)?;
    put_octal(&mut h[124..136], size)?;
    put_octal(&mut h[136..148], 0)?;
    h[148..156].fill(b' ');
    h[156] = b'0';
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
        || (h[156] != b'0' && h[156] != 0)
        || h[157..257].iter().any(|b| *b != 0)
        || h[345..512].iter().any(|b| *b != 0)
    {
        return Err(INVALID);
    }
    let end = h[..100].iter().position(|b| *b == 0).ok_or(INVALID)?;
    if h[end..100].iter().any(|b| *b != 0) {
        return Err(INVALID);
    }
    let name = core::str::from_utf8(&h[..end]).map_err(|_| INVALID)?;
    member_name(name)?;
    let size = octal(&h[124..136])?;
    if size > ARCHIVE_LIMIT {
        return Err(TOO_LARGE);
    }
    Ok((name, size))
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
        for name in ["../escape", "/absolute", ".", "..", "a/b", "a\\b", ""] {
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
        for name in ["../escape", "/absolute", "a/b", "a\\b", ".", "..", "a\x1b"] {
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
}
