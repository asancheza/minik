//! Bounded presentation of the existing verified `pkg search` and `pkg list` output.
use crate::desktop::Text;

pub const LIMIT: usize = 16;
#[derive(Clone, Default)]
pub struct Entry {
    pub name: Text<24>,
    pub version: Text<24>,
    pub size: Option<usize>,
    pub installed: bool,
}

pub fn parse(
    output: &str,
    installed: bool,
    entries: &mut [Entry; LIMIT],
) -> Result<usize, &'static str> {
    let mut count = 0;
    for line in output.lines().filter(|line| !line.is_empty()) {
        if count == LIMIT {
            return Err("Package output exceeds 16 entries");
        }
        let mut parts = line.split_whitespace();
        let name = parts.next().ok_or("Missing package name")?;
        let version = parts.next().ok_or("Missing package version")?;
        let value = parts.next().ok_or("Missing package state")?;
        if !minik_pkg::valid_name(name) || !minik_pkg::valid_version(version) {
            return Err("Invalid package output");
        }
        if entries[..count]
            .iter()
            .any(|entry| entry.name.as_str() == name)
        {
            return Err("Duplicate package output");
        }
        let size = if installed {
            if value != "installed" || parts.next().is_some() {
                return Err("Package is pending or has invalid installed state");
            }
            None
        } else {
            let size = value.parse::<usize>().map_err(|_| "Invalid package size")?;
            if !(64..=minik_pkg::MAX_ARTIFACT).contains(&size)
                || parts.next() != Some("bytes")
                || parts.next().is_some()
            {
                return Err("Invalid package size output");
            }
            Some(size)
        };
        let mut entry = Entry {
            size,
            installed,
            ..Entry::default()
        };
        entry
            .name
            .set(name)
            .map_err(|_| "Package name exceeds bound")?;
        entry
            .version
            .set(version)
            .map_err(|_| "Package version exceeds bound")?;
        entries[count] = entry;
        count += 1;
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::fmt::Write;
    #[test]
    fn verified_output_only() {
        let mut entries = core::array::from_fn(|_| Entry::default());
        assert_eq!(
            parse("hello 1.2.3 65536 bytes\n", false, &mut entries),
            Ok(1)
        );
        assert_eq!(entries[0].size, Some(65536));
        assert_eq!(parse("hello 1.2.3 installed\n", true, &mut entries), Ok(1));
        assert!(entries[0].installed);
        assert!(parse("hello 1.2.3 pending (not installed)\n", true, &mut entries).is_err());
        assert!(parse("../hello 1.2.3 64 bytes\n", false, &mut entries).is_err());
        assert!(parse("hello 1.2.3 1048577 bytes\n", false, &mut entries).is_err());
        assert!(parse(
            "hello 1.2.3 64 bytes\nhello 1.2.3 64 bytes\n",
            false,
            &mut entries
        )
        .is_err());
        assert_eq!(parse("", false, &mut entries), Ok(0));
    }
    #[test]
    fn catalogue_bound_is_enforced_without_partial_success() {
        let mut output = Text::<1024>::default();
        let mut entries = core::array::from_fn(|_| Entry::default());
        for index in 0..LIMIT {
            writeln!(output, "app{index} 1.0.0 64 bytes").unwrap();
        }
        assert_eq!(parse(output.as_str(), false, &mut entries), Ok(LIMIT));
        writeln!(output, "extra 1.0.0 64 bytes").unwrap();
        assert!(parse(output.as_str(), false, &mut entries).is_err());
        assert!(parse("pkg: signature rejected\n", false, &mut entries).is_err());
    }
}
