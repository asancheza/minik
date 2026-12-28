use crate::{INVALID, TOO_LARGE};

pub const MAX_ARGC: usize = 128;
pub const MAX_ENV: usize = 8;
pub const MAX_ENV_EXT: usize = 16;
pub type ArgVector = TextVector<512>;
pub type EnvVector = TextVector<1280>;
pub type EnvVectorExt = TextVector<3072>;

/// Counted UTF-8 strings, each including a terminating NUL in `bytes`.
#[derive(Clone, Copy)]
#[repr(C)]
pub struct TextVector<const N: usize> {
    pub count: u64,
    pub used: u64,
    pub bytes: [u8; N],
}

impl<const N: usize> Default for TextVector<N> {
    fn default() -> Self {
        Self::EMPTY
    }
}

impl<const N: usize> TextVector<N> {
    pub const EMPTY: Self = Self {
        count: 0,
        used: 0,
        bytes: [0; N],
    };

    pub fn validate(&self, limit: usize) -> Result<(), i64> {
        if self.used > N as u64 || self.count > limit as u64 {
            return Err(TOO_LARGE);
        }
        let bytes = &self.bytes[..self.used as usize];
        if (!bytes.is_empty() && bytes.last() != Some(&0))
            || bytes.iter().filter(|&&b| b == 0).count() as u64 != self.count
            || core::str::from_utf8(bytes).is_err()
        {
            return Err(INVALID);
        }
        Ok(())
    }

    pub fn push(&mut self, text: &str, limit: usize) -> Result<(), i64> {
        self.validate(limit)?;
        if text.as_bytes().contains(&0) {
            return Err(INVALID);
        }
        let end = (self.used as usize)
            .checked_add(text.len() + 1)
            .filter(|&end| end <= N)
            .ok_or(TOO_LARGE)?;
        if self.count == limit as u64 {
            return Err(TOO_LARGE);
        }
        self.bytes[self.used as usize..end - 1].copy_from_slice(text.as_bytes());
        self.bytes[end - 1] = 0;
        self.used = end as u64;
        self.count += 1;
        Ok(())
    }

    /// Call only on a validated vector (typed user wrappers validate syscall results).
    pub fn iter(&self) -> impl Iterator<Item = &str> {
        self.bytes[..self.used as usize]
            .split(|&b| b == 0)
            .take(self.count as usize)
            .map(|s| core::str::from_utf8(s).expect("validated argument vector"))
    }
}

fn env_name_limit(name: &str, limit: usize) -> bool {
    !name.is_empty()
        && name.len() <= limit
        && name
            .bytes()
            .enumerate()
            .all(|(i, b)| b == b'_' || b.is_ascii_alphabetic() || (i != 0 && b.is_ascii_digit()))
}

pub fn env_name(name: &str) -> bool {
    env_name_limit(name, 16)
}

pub fn env_name_extended(name: &str) -> bool {
    env_name_limit(name, 32)
}

impl<const N: usize> TextVector<N> {
    pub fn get(&self, name: &str) -> Option<&str> {
        self.iter()
            .filter_map(|entry| entry.split_once('='))
            .find_map(|(key, value)| (key == name).then_some(value))
    }

    fn set_environment(
        &mut self,
        name: &str,
        value: Option<&str>,
        count: usize,
        key_limit: usize,
    ) -> Result<(), i64> {
        if !env_name_limit(name, key_limit) || value.is_some_and(|v| v.as_bytes().contains(&0)) {
            return Err(INVALID);
        }
        if value.is_some_and(|v| v.len() > 128) {
            return Err(TOO_LARGE);
        }
        self.validate(count)?;
        let mut next = Self::EMPTY;
        for entry in self.iter() {
            if entry.split_once('=').is_none_or(|(key, _)| key != name) {
                next.push(entry, count)?;
            }
        }
        if let Some(value) = value {
            let mut entry = [0; 162];
            entry[..name.len()].copy_from_slice(name.as_bytes());
            entry[name.len()] = b'=';
            entry[name.len() + 1..name.len() + 1 + value.len()].copy_from_slice(value.as_bytes());
            next.push(
                core::str::from_utf8(&entry[..name.len() + 1 + value.len()])
                    .map_err(|_| INVALID)?,
                count,
            )?;
        }
        *self = next;
        Ok(())
    }
}

impl EnvVector {
    pub fn set(&mut self, name: &str, value: Option<&str>) -> Result<(), i64> {
        self.set_environment(name, value, MAX_ENV, 16)
    }

    pub fn extended(&self) -> Result<EnvVectorExt, i64> {
        self.validate(MAX_ENV)?;
        let mut extended = EnvVectorExt::EMPTY;
        for entry in self.iter() {
            let (name, value) = entry.split_once('=').ok_or(INVALID)?;
            if !env_name(name) || value.len() > 128 {
                return Err(INVALID);
            }
            extended.push(entry, MAX_ENV_EXT)?;
        }
        Ok(extended)
    }
}

impl EnvVectorExt {
    pub fn set(&mut self, name: &str, value: Option<&str>) -> Result<(), i64> {
        self.set_environment(name, value, MAX_ENV_EXT, 32)
    }

    pub fn legacy(&self) -> Result<EnvVector, i64> {
        self.validate(MAX_ENV_EXT)?;
        let mut legacy = EnvVector::EMPTY;
        for entry in self.iter() {
            let (name, value) = entry.split_once('=').ok_or(INVALID)?;
            if !env_name(name) || value.len() > 128 {
                return Err(TOO_LARGE);
            }
            legacy.push(entry, MAX_ENV)?;
        }
        Ok(legacy)
    }
}

/// Explicit executable and legacy raw text are independent of decoded argv.
#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct SpawnVector {
    pub program: u64,
    pub program_len: u64,
    pub command: u64,
    pub command_len: u64,
    pub argv: u64,
    pub stdio: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_and_utf8_arguments_roundtrip_and_validate() {
        let mut args = ArgVector::EMPTY;
        for value in ["probe", "", "a b", "é"] {
            args.push(value, MAX_ARGC).unwrap();
        }
        assert_eq!(
            args.iter().collect::<std::vec::Vec<_>>(),
            ["probe", "", "a b", "é"]
        );
        args.count += 1;
        assert_eq!(args.validate(MAX_ARGC), Err(INVALID));
        args.used = u64::MAX;
        assert_eq!(args.validate(MAX_ARGC), Err(TOO_LARGE));
    }

    #[test]
    fn environment_replacement_and_capacity_are_atomic() {
        let mut env = EnvVector::EMPTY;
        for name in ["A", "B", "C", "D", "E", "F", "G", "H"] {
            env.set(name, Some("original")).unwrap();
        }
        assert_eq!(env.set("I", Some("extra")), Err(TOO_LARGE));
        assert_eq!(env.count, 8);
        env.set("A", Some("")).unwrap();
        assert_eq!(env.get("A"), Some(""));
        assert_eq!(env.set("A", Some(&"x".repeat(129))), Err(TOO_LARGE));
        assert_eq!(env.get("A"), Some(""));
        env.set("B", None).unwrap();
        env.set("I", Some("new")).unwrap();
        assert_eq!(env.get("B"), None);
        assert_eq!(env.set("1BAD", Some("x")), Err(INVALID));
    }

    #[test]
    fn extended_environment_bounds_and_legacy_conversion_are_atomic() {
        let mut env = EnvVectorExt::EMPTY;
        let key = "ABCDEFGHIJKLMNOPQRSTUVWXYZABCDEF";
        env.set(key, Some(&"x".repeat(128))).unwrap();
        assert_eq!(env.get(key).unwrap().len(), 128);
        assert_eq!(env.legacy().err(), Some(TOO_LARGE));
        assert_eq!(env.set(&std::format!("{key}G"), Some("bad")), Err(INVALID));
        assert_eq!(env.set(key, Some(&"x".repeat(129))), Err(TOO_LARGE));
        assert_eq!(env.count, 1);
        for i in 0..15 {
            env.set(&std::format!("KEY{i}"), Some("value")).unwrap();
        }
        assert_eq!(env.set("SEVENTEENTH", Some("extra")), Err(TOO_LARGE));
        assert_eq!(env.count, 16);
        env.set(key, None).unwrap();
        assert_eq!(env.get(key), None);
        let mut legacy = EnvVector::EMPTY;
        legacy.set("TERM", Some("xterm")).unwrap();
        assert_eq!(
            legacy.extended().unwrap().legacy().unwrap().get("TERM"),
            Some("xterm")
        );
    }
}
