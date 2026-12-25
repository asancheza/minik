#![no_std]
#![no_main]
use minik_user::{self as os, filetools as ft};
os::entry!(main);

fn create(archive: &str, paths: &[&str]) -> os::Result<()> {
    if paths.len() > ft::MEMBERS {
        return Err(os::TOO_LARGE);
    }
    let mut tree = ft::Tree::default();
    let mut total = 1024usize;
    for path in paths {
        let name = path
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .ok_or(os::INVALID)?;
        tree.add(path, name)?;
    }
    for entry in &tree.entries[..tree.len] {
        ft::member_name(entry.name.text())?;
        total = total
            .checked_add(512 + ft::padded(if entry.directory { 0 } else { entry.size })?)
            .ok_or(os::TOO_LARGE)?;
        if total > ft::ARCHIVE_LIMIT {
            return Err(os::TOO_LARGE);
        }
    }
    let output = if archive == "-" {
        1
    } else {
        ft::absent(archive)?;
        if total > os::file_limit(archive)? {
            return Err(os::TOO_LARGE);
        }
        let fd = os::open(archive, os::OPEN_WRITE | os::OPEN_CREATE)?;
        let stat = ft::regular(fd)?;
        if stat.size != 0 || tree.entries[..tree.len].iter().any(|e| e.node == stat.node) {
            return Err(os::EXISTS);
        }
        fd
    };
    for entry in &tree.entries[..tree.len] {
        if entry.directory {
            let stat = os::control::stat(entry.source.text())?;
            if stat.node != entry.node || stat.kind != 1 {
                return Err(os::INVALID);
            }
            os::read_dir(entry.source.text(), 0)?;
            os::write_all(output, &ft::typed_header(entry.name.text(), 0, true)?)?;
            continue;
        }
        let fd = os::open(entry.source.text(), os::OPEN_READ)?;
        let stat = ft::regular(fd)?;
        if stat.node != entry.node || stat.size != entry.size as u64 {
            return Err(os::INVALID);
        }
        let size = entry.size;
        os::write_all(output, &ft::header(entry.name.text(), size)?)?;
        ft::copy_exact(fd, output, size)?;
        os::close(fd)?;
        os::write_all(output, &[0; 512][..ft::padded(size)? - size])?;
    }
    os::write_all(output, &[0; 1024])?;
    if output != 1 {
        os::close(output)?;
    }
    Ok(())
}

fn consume(archive: &str, directory: Option<&str>, preflight: bool) -> os::Result<()> {
    if let Some(path) = directory {
        if os::control::stat(path)?.kind != 1 {
            return Err(os::NOT_DIR);
        }
    }
    let input = if archive == "-" {
        0
    } else {
        os::open(archive, os::OPEN_READ)?
    };
    let mut total = 0usize;
    let mut members = 0;
    let mut seen = [ft::Path::EMPTY; ft::MEMBERS];
    let mut directories = [false; ft::MEMBERS];
    let mut limit = None;
    loop {
        let mut h = [0; 512];
        ft::read_exact(input, &mut h)?;
        total = total.checked_add(512).ok_or(os::TOO_LARGE)?;
        if total > ft::ARCHIVE_LIMIT {
            return Err(os::TOO_LARGE);
        }
        if h == [0; 512] {
            ft::read_exact(input, &mut h)?;
            if h != [0; 512] {
                return Err(os::INVALID);
            }
            total += 512;
            if total > ft::ARCHIVE_LIMIT {
                return Err(os::TOO_LARGE);
            }
            // Standard writers may add zero record padding, but never another archive.
            loop {
                let n = os::read(input, &mut h)?;
                if n == 0 {
                    break;
                }
                total = total.checked_add(n).ok_or(os::TOO_LARGE)?;
                if total > ft::ARCHIVE_LIMIT {
                    return Err(os::TOO_LARGE);
                }
                if h[..n].iter().any(|b| *b != 0) {
                    return Err(os::INVALID);
                }
            }
            if total % 512 != 0 {
                return Err(os::INVALID);
            }
            break;
        }
        let (name, size) = ft::parse_header(&h)?;
        if members == ft::MEMBERS {
            return Err(os::TOO_LARGE);
        }
        ft::check_member(&seen[..members], &directories[..members], name)?;
        let is_directory = h[156] == b'5';
        seen[members] = ft::Path::new(name)?;
        directories[members] = is_directory;
        members += 1;
        let padded = ft::padded(size)?;
        total = total.checked_add(padded).ok_or(os::TOO_LARGE)?;
        if total > ft::ARCHIVE_LIMIT - 1024 {
            return Err(os::TOO_LARGE);
        }
        let output = if let Some(parent) = directory {
            let mut buffer = [0; os::MAX_PATH];
            let path = ft::joined(parent, name, &mut buffer)?;
            ft::absent(path)?;
            if limit.is_none() {
                limit = Some(os::file_limit(path)?);
            }
            if size > limit.ok_or(os::INVALID)? {
                return Err(os::TOO_LARGE);
            }
            if preflight {
                None
            } else if is_directory {
                os::create(path, true)?;
                None
            } else {
                let fd = os::open(path, os::OPEN_WRITE | os::OPEN_CREATE)?;
                if ft::regular(fd)?.size != 0 {
                    return Err(os::EXISTS);
                }
                Some(fd)
            }
        } else {
            os::println!("{} {}", name, size);
            None
        };
        let mut remaining = size;
        let mut buffer = [0; ft::STREAM];
        while remaining != 0 {
            let n = remaining.min(buffer.len());
            ft::read_exact(input, &mut buffer[..n])?;
            if let Some(fd) = output {
                os::write_all(fd, &buffer[..n])?;
            }
            remaining -= n;
        }
        if let Some(fd) = output {
            os::close(fd)?;
        }
        ft::read_exact(input, &mut buffer[..padded - size])?;
        if buffer[..padded - size].iter().any(|b| *b != 0) {
            return Err(os::INVALID);
        }
    }
    if input != 0 {
        os::close(input)?;
    }
    Ok(())
}

fn run(args: &str) -> os::Result<()> {
    let mut words = args.split_whitespace().skip(1);
    let mode = words.next().ok_or(os::INVALID)?;
    let archive = words.next().ok_or(os::INVALID)?;
    match mode {
        "-cf" => {
            let mut paths = [""; ft::MEMBERS];
            let mut count = 0;
            for path in words {
                if count == paths.len() {
                    return Err(os::TOO_LARGE);
                }
                paths[count] = path;
                count += 1;
            }
            create(archive, &paths[..count])
        }
        "-tf" if words.next().is_none() => consume(archive, None, false),
        "-xf" => {
            if words.next() != Some("-C") {
                return Err(os::INVALID);
            }
            let directory = words.next().ok_or(os::INVALID)?;
            if words.next().is_some() {
                return Err(os::INVALID);
            }
            if archive != "-" {
                consume(archive, Some(directory), true)?;
            }
            consume(archive, Some(directory), false)
        }
        _ => Err(os::INVALID),
    }
}
fn main() -> i32 {
    let mut buffer = [0; os::MAX_ARGS];
    let args = os::require(os::args(&mut buffer), "tar: args");
    match run(args) {
        Ok(()) => 0,
        Err(e) => {
            os::eprintln!("tar: {}", os::error_message(e));
            os::eprintln!("tar: multi-member output may be partial");
            os::eprintln!("usage: tar -cf ARCHIVE FILE... | -tf ARCHIVE | -xf ARCHIVE -C DIR");
            2
        }
    }
}
