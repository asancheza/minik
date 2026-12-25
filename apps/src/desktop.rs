//! Bounded shared desktop input and persisted preference model.
use core::fmt::{self, Write};

#[derive(Clone)]
pub struct Text<const N: usize> {
    bytes: [u8; N],
    len: usize,
}
impl<const N: usize> Default for Text<N> {
    fn default() -> Self {
        Self {
            bytes: [0; N],
            len: 0,
        }
    }
}
impl<const N: usize> Text<N> {
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).expect("ASCII desktop input")
    }
    pub fn set(&mut self, value: &str) -> Result<(), fmt::Error> {
        if !value.is_ascii() || value.len() > N {
            return Err(fmt::Error);
        }
        self.len = 0;
        self.write_str(value)
    }
    pub fn push(&mut self, byte: u8) -> bool {
        if (32..127).contains(&byte) && self.len < N {
            self.bytes[self.len] = byte;
            self.len += 1;
            return true;
        }
        false
    }
    pub fn pop(&mut self) {
        self.len = self.len.saturating_sub(1);
    }
}
impl<const N: usize> fmt::Write for Text<N> {
    fn write_str(&mut self, value: &str) -> fmt::Result {
        if !value.is_ascii() || self.len + value.len() > N {
            return Err(fmt::Error);
        }
        self.bytes[self.len..self.len + value.len()].copy_from_slice(value.as_bytes());
        self.len += value.len();
        Ok(())
    }
}

pub fn child_path(parent: &str, name: &str) -> Result<Text<127>, fmt::Error> {
    if !valid_path(parent)
        || name.is_empty()
        || name == "."
        || name == ".."
        || name.bytes().any(|b| !b.is_ascii_graphic() || b == b'/')
    {
        return Err(fmt::Error);
    }
    let mut path = Text::default();
    use fmt::Write;
    write!(
        path,
        "{}{}{}",
        parent,
        if parent == "/" { "" } else { "/" },
        name
    )?;
    Ok(path)
}
pub fn valid_path(path: &str) -> bool {
    path == "/"
        || (path.starts_with('/')
            && path.len() < 128
            && path.bytes().all(|b| b.is_ascii_graphic())
            && (path == "/" || !path.ends_with('/'))
            && !path
                .split('/')
                .skip(1)
                .any(|part| part.is_empty() || part == "." || part == ".."))
}
pub fn parent_path(path: &str) -> &str {
    match path.rfind('/') {
        Some(0) | None => "/",
        Some(at) => &path[..at],
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Preferences {
    pub light: bool,
    pub accent: u8,
    pub footer: bool,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            light: false,
            accent: 0,
            footer: true,
        }
    }
}
impl Preferences {
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != 8
            || &bytes[..4] != b"MDP1"
            || bytes[4] > 1
            || bytes[5] > 2
            || bytes[6] > 1
            || bytes[7] != b'\n'
        {
            return None;
        }
        Some(Self {
            light: bytes[4] != 0,
            accent: bytes[5],
            footer: bytes[6] != 0,
        })
    }
    pub fn encode(self) -> [u8; 8] {
        [
            b'M',
            b'D',
            b'P',
            b'1',
            u8::from(self.light),
            self.accent,
            u8::from(self.footer),
            b'\n',
        ]
    }
    pub fn accent_color(self) -> u32 {
        [0x537de8, 0x8c65d8, 0x208c80][self.accent as usize]
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    #[test]
    fn navigation_never_builds_ambiguous_or_overflowing_paths() {
        assert_eq!(child_path("/", "data").unwrap().as_str(), "/data");
        assert_eq!(
            child_path("/data", "note.txt").unwrap().as_str(),
            "/data/note.txt"
        );
        for name in ["..", ".", "a/b", "a\nb", ""] {
            assert!(child_path("/data", name).is_err());
        }
        for path in ["data", "/data/", "/data//x", "/data/../bin"] {
            assert!(!valid_path(path));
        }
        assert!(child_path(&std::format!("/{}", "a".repeat(120)), "toolong").is_err());
        assert_eq!(parent_path("/data/notes"), "/data");
        assert_eq!(parent_path("/data"), "/");
    }
    #[test]
    fn preferences_round_trip_and_reject_corruption() {
        let p = Preferences {
            light: true,
            accent: 2,
            footer: false,
        };
        assert_eq!(Preferences::decode(&p.encode()), Some(p));
        assert_eq!(Preferences::decode(b"MDP1\x01\x03\x01\n"), None);
        assert_eq!(Preferences::decode(b"MDP1"), None);
        assert_eq!(Preferences::decode(b"MDP1\x01\x02\x01\nx"), None);
    }
}
