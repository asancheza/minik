use crate::{read_dir, read_file, Result, FILE_CAPACITY, INVALID, TOO_LARGE};

pub fn read(path: &str, output: &mut [u8; FILE_CAPACITY]) -> Result<usize> {
    let length = read_file(path, output)?;
    if length == output.len() {
        let (parent, name) = path.rsplit_once('/').ok_or(INVALID)?;
        let parent = if parent.is_empty() { "/" } else { parent };
        let mut index = 0;
        loop {
            let entry = read_dir(parent, index)?.ok_or(crate::NOT_FOUND)?;
            if crate::name(&entry.name)? == name {
                if entry.size > output.len() as u64 {
                    return Err(TOO_LARGE);
                }
                break;
            }
            index += 1;
        }
    }
    Ok(length)
}

pub fn counted_path(args: &str) -> Result<(&str, usize)> {
    let mut parts = args.split_whitespace().skip(1);
    let first = parts.next().ok_or(INVALID)?;
    let (path, count) = if first == "-n" || first.starts_with("-n") {
        let value = if first == "-n" {
            parts.next().ok_or(INVALID)?
        } else {
            &first[2..]
        };
        if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
            return Err(INVALID);
        }
        (
            parts.next().ok_or(INVALID)?,
            value.parse::<usize>().map_err(|_| INVALID)?,
        )
    } else {
        (first, 10)
    };
    if parts.next().is_some() || path.starts_with('-') {
        return Err(INVALID);
    }
    Ok((path, count))
}

pub fn print(bytes: &[u8]) {
    crate::terminal::print_safe(bytes);
    if !bytes.is_empty() && !bytes.ends_with(b"\n") {
        crate::println!();
    }
}
