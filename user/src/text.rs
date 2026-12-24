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

pub fn counted_path(args: &str) -> Result<(Option<&str>, usize)> {
    let mut parts = args.split_whitespace().skip(1);
    let Some(first) = parts.next() else {
        return Ok((None, 10));
    };
    let (path, count) = if first == "-n" || first.starts_with("-n") {
        let value = if first == "-n" {
            parts.next().ok_or(INVALID)?
        } else {
            &first[2..]
        };
        if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
            return Err(INVALID);
        }
        (parts.next(), value.parse::<usize>().map_err(|_| INVALID)?)
    } else {
        (Some(first), 10)
    };
    if parts.next().is_some() || path.is_some_and(|p| p.starts_with('-') && p != "-") {
        return Err(INVALID);
    }
    Ok((path, count))
}

pub fn print(bytes: &[u8]) {
    crate::terminal::print_safe(bytes);
    if crate::require(crate::is_console(1), "output descriptor")
        && !bytes.is_empty()
        && !bytes.ends_with(b"\n")
    {
        crate::println!();
    }
}

pub struct Input {
    fd: u64,
}

impl Input {
    pub fn open(path: Option<&str>) -> Result<Self> {
        Ok(Self {
            fd: match path {
                None | Some("-") => 0,
                Some(path) => crate::open(path, crate::OPEN_READ)?,
            },
        })
    }

    pub fn read(&self, bytes: &mut [u8]) -> Result<usize> {
        crate::read(self.fd, bytes)
    }
}

impl Drop for Input {
    fn drop(&mut self) {
        if self.fd != 0 {
            crate::require(crate::close(self.fd), "close input");
        }
    }
}
