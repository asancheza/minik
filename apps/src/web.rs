#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    BadRequest,
    Forbidden,
    TooLong,
}

fn hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

pub fn path<'a>(root: &str, target: &str, output: &'a mut [u8; 128]) -> Result<&'a str, Error> {
    if !target.starts_with('/') || target.starts_with("//") || target.contains('#') {
        return Err(Error::BadRequest);
    }
    let target = target
        .split('?')
        .next()
        .ok_or(Error::BadRequest)?
        .as_bytes();
    if root.len() >= output.len() {
        return Err(Error::TooLong);
    }
    output[..root.len()].copy_from_slice(root.as_bytes());
    let mut len = root.len();
    let mut i = 0;
    while i < target.len() {
        let mut byte = target[i];
        if byte == b'%' {
            byte = hex(*target.get(i + 1).ok_or(Error::BadRequest)?)
                .zip(hex(*target.get(i + 2).ok_or(Error::BadRequest)?))
                .map(|(a, b)| a * 16 + b)
                .ok_or(Error::BadRequest)?;
            i += 2;
            // Encoded separators are rejected rather than normalized.
            if matches!(byte, b'/' | b'\\') {
                return Err(Error::Forbidden);
            }
        }
        if !(0x21..=0x7e).contains(&byte) || matches!(byte, b'\\' | b'%') {
            return Err(Error::Forbidden);
        }
        if len + 1 >= output.len() {
            return Err(Error::TooLong);
        }
        output[len] = byte;
        len += 1;
        i += 1;
    }
    let suffix = core::str::from_utf8(&output[root.len()..len]).map_err(|_| Error::BadRequest)?;
    if suffix != "/"
        && suffix
            .split('/')
            .skip(1)
            .any(|part| matches!(part, "." | ".." | ""))
    {
        return Err(Error::Forbidden);
    }
    if suffix == "/" {
        let index = b"index.html";
        if len + index.len() >= output.len() {
            return Err(Error::TooLong);
        }
        output[len..len + index.len()].copy_from_slice(index);
        len += index.len();
    }
    core::str::from_utf8(&output[..len]).map_err(|_| Error::BadRequest)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scoped_decoding() {
        let mut p = [0; 128];
        assert_eq!(path("/data", "/doc.txt?v=1", &mut p), Ok("/data/doc.txt"));
        assert_eq!(path("/data/site", "/", &mut p), Ok("/data/site/index.html"));
        for target in [
            "/../x",
            "/%2e%2e/x",
            "/%2fetc",
            "/a\\b",
            "/a//b",
            "/%252e",
            "/%00",
            "/%1b",
        ] {
            assert_eq!(path("/data", target, &mut p), Err(Error::Forbidden));
        }
        assert_eq!(path("/data", "/%q1", &mut p), Err(Error::BadRequest));
    }
}
