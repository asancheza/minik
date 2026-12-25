#![no_std]
#![no_main]
use minik_user::{self as os, filetools as ft};
os::entry!(main);

fn create(archive: &str, paths: &[&str]) -> os::Result<()> {
    if paths.len() > ft::MEMBERS {
        return Err(os::TOO_LARGE);
    }
    let mut sizes = [0usize; ft::MEMBERS];
    let mut nodes = [0u64; ft::MEMBERS];
    let mut names = [""; ft::MEMBERS];
    let mut total = 1024usize;
    for (i, path) in paths.iter().enumerate() {
        let name = path.rsplit('/').next().ok_or(os::INVALID)?;
        ft::member_name(name)?;
        if names[..i].contains(&name) {
            return Err(os::EXISTS);
        }
        names[i] = name;
        let fd = os::open(path, os::OPEN_READ)?;
        let stat = ft::regular(fd)?;
        os::close(fd)?;
        sizes[i] = usize::try_from(stat.size).map_err(|_| os::TOO_LARGE)?;
        nodes[i] = stat.node;
        total = total
            .checked_add(512 + ft::padded(sizes[i])?)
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
        if stat.size != 0 || nodes[..paths.len()].contains(&stat.node) {
            return Err(os::EXISTS);
        }
        fd
    };
    for (i, path) in paths.iter().enumerate() {
        let fd = os::open(path, os::OPEN_READ)?;
        let stat = ft::regular(fd)?;
        if stat.node != nodes[i] || stat.size != sizes[i] as u64 {
            return Err(os::INVALID);
        }
        os::write_all(output, &ft::header(names[i], sizes[i])?)?;
        ft::copy_exact(fd, output, sizes[i])?;
        os::close(fd)?;
        os::write_all(output, &[0; 512][..ft::padded(sizes[i])? - sizes[i]])?;
    }
    os::write_all(output, &[0; 1024])?;
    if output != 1 {
        os::close(output)?;
    }
    Ok(())
}

fn consume(archive: &str, directory: Option<&str>) -> os::Result<()> {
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
    let mut seen = [[0u8; 48]; ft::MEMBERS];
    let mut lengths = [0usize; ft::MEMBERS];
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
        for i in 0..members {
            if &seen[i][..lengths[i]] == name.as_bytes() {
                return Err(os::EXISTS);
            }
        }
        seen[members][..name.len()].copy_from_slice(name.as_bytes());
        lengths[members] = name.len();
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
            if size > os::file_limit(path)? {
                return Err(os::TOO_LARGE);
            }
            let fd = os::open(path, os::OPEN_WRITE | os::OPEN_CREATE)?;
            if ft::regular(fd)?.size != 0 {
                return Err(os::EXISTS);
            }
            Some(fd)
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
        "-tf" if words.next().is_none() => consume(archive, None),
        "-xf" => {
            if words.next() != Some("-C") {
                return Err(os::INVALID);
            }
            let directory = words.next().ok_or(os::INVALID)?;
            if words.next().is_some() {
                return Err(os::INVALID);
            }
            consume(archive, Some(directory))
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
            os::eprintln!("usage: tar -cf ARCHIVE FILE... | -tf ARCHIVE | -xf ARCHIVE -C DIR");
            2
        }
    }
}
