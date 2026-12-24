#![no_std]

use minik_json::{Document, Kind, Limits, Token, Value};

pub const MAX_PACKAGES: usize = 16;
pub const MAX_ARTIFACT: usize = 256 * 1024;
pub const MAX_CATALOG: usize = 16 * 1024;
pub const MAX_STATE: usize = 8192;
pub const TOKEN_COUNT: usize = 512;
pub const ABI: u64 = 1;
pub const ARCH: &str = "x86_64";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Json,
    Schema,
    Name,
    Version,
    Size,
    Digest,
    Compatibility,
    Expired,
    Duplicate,
    Elf,
    State,
}

type Result<T> = core::result::Result<T, Error>;

impl From<minik_json::Error> for Error {
    fn from(_: minik_json::Error) -> Self {
        Self::Json
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Package<'a> {
    pub name: &'a str,
    pub version: &'a str,
    pub path: &'a str,
    pub size: usize,
    pub digest: [u8; 32],
}

impl Package<'_> {
    pub const EMPTY: Self = Self {
        name: "",
        version: "",
        path: "",
        size: 0,
        digest: [0; 32],
    };
}

pub struct Catalog<'a> {
    pub serial: u64,
    pub expires: u64,
    pub packages: [Package<'a>; MAX_PACKAGES],
    pub count: usize,
}

fn fields(value: Value<'_, '_>, names: &[&str]) -> Result<()> {
    if value.kind() != Kind::Object || value.children()?.count() != names.len() * 2 {
        return Err(Error::Schema);
    }
    for name in names {
        value.member(name)?.ok_or(Error::Schema)?;
    }
    Ok(())
}

fn member<'a, 't>(value: Value<'a, 't>, name: &str) -> Result<Value<'a, 't>> {
    value.member(name)?.ok_or(Error::Schema)
}

fn string<'a>(value: Value<'a, '_>) -> Result<&'a str> {
    if value.kind() != Kind::String || value.raw().contains('\\') {
        return Err(Error::Schema);
    }
    let raw = value.raw();
    Ok(&raw[1..raw.len() - 1])
}

pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 24
        && name
            .bytes()
            .enumerate()
            .all(|(i, b)| b.is_ascii_lowercase() || b.is_ascii_digit() || (i > 0 && b == b'-'))
}

pub fn valid_version(version: &str) -> bool {
    let mut count = 0;
    for part in version.split('.') {
        count += 1;
        if part.is_empty()
            || part.len() > 6
            || (part.len() > 1 && part.starts_with('0'))
            || !part.bytes().all(|b| b.is_ascii_digit())
        {
            return false;
        }
    }
    count == 3
}

pub fn digest(text: &str) -> Result<[u8; 32]> {
    if text.len() != 64
        || !text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(Error::Digest);
    }
    let mut output = [0; 32];
    for (index, byte) in output.iter_mut().enumerate() {
        *byte =
            u8::from_str_radix(&text[index * 2..index * 2 + 2], 16).map_err(|_| Error::Digest)?;
    }
    Ok(output)
}

impl<'a> Catalog<'a> {
    pub fn parse(input: &'a str, tokens: &mut [Token], now: u64) -> Result<Self> {
        if input.len() > MAX_CATALOG {
            return Err(Error::Size);
        }
        let doc = Document::parse(
            input,
            tokens,
            Limits {
                depth: 4,
                tokens: TOKEN_COUNT,
                string_bytes: 96,
            },
        )?;
        let root = doc.root();
        fields(
            root,
            &["format", "arch", "abi", "serial", "expires", "packages"],
        )?;
        if member(root, "format")?.u64()? != 1
            || string(member(root, "arch")?)? != ARCH
            || member(root, "abi")?.u64()? != ABI
        {
            return Err(Error::Compatibility);
        }
        let serial = member(root, "serial")?.u64()?;
        let expires = member(root, "expires")?.u64()?;
        if serial == 0 || serial > 1 << 53 {
            return Err(Error::Schema);
        }
        if expires <= now || expires > now.saturating_add(90 * 86400) {
            return Err(Error::Expired);
        }
        let array = member(root, "packages")?;
        if array.kind() != Kind::Array {
            return Err(Error::Schema);
        }
        let mut catalog = Self {
            serial,
            expires,
            packages: [Package::EMPTY; MAX_PACKAGES],
            count: 0,
        };
        for value in array.children()? {
            if catalog.count == MAX_PACKAGES {
                return Err(Error::Size);
            }
            fields(value, &["name", "version", "path", "size", "sha256"])?;
            let name = string(member(value, "name")?)?;
            let version = string(member(value, "version")?)?;
            let path = string(member(value, "path")?)?;
            let size = usize::try_from(member(value, "size")?.u64()?).map_err(|_| Error::Size)?;
            if !valid_name(name) {
                return Err(Error::Name);
            }
            if !valid_version(version) {
                return Err(Error::Version);
            }
            if path.len() != name.len() + version.len() + 5
                || !path.starts_with(name)
                || !path[name.len()..].starts_with('-')
                || &path[name.len() + 1..path.len() - 4] != version
                || !path.ends_with(".elf")
            {
                return Err(Error::Name);
            }
            if !(64..=MAX_ARTIFACT).contains(&size) {
                return Err(Error::Size);
            }
            if catalog.packages[..catalog.count]
                .iter()
                .any(|p| p.name == name)
            {
                return Err(Error::Duplicate);
            }
            catalog.packages[catalog.count] = Package {
                name,
                version,
                path,
                size,
                digest: digest(string(member(value, "sha256")?)?)?,
            };
            catalog.count += 1;
        }
        if catalog.count == 0 {
            return Err(Error::Schema);
        }
        Ok(catalog)
    }
}

fn u16_at(data: &[u8], offset: usize) -> Result<u16> {
    Ok(u16::from_le_bytes(
        data.get(offset..offset + 2)
            .ok_or(Error::Elf)?
            .try_into()
            .map_err(|_| Error::Elf)?,
    ))
}
fn u32_at(data: &[u8], offset: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(
        data.get(offset..offset + 4)
            .ok_or(Error::Elf)?
            .try_into()
            .map_err(|_| Error::Elf)?,
    ))
}
fn u64_at(data: &[u8], offset: usize) -> Result<u64> {
    Ok(u64::from_le_bytes(
        data.get(offset..offset + 8)
            .ok_or(Error::Elf)?
            .try_into()
            .map_err(|_| Error::Elf)?,
    ))
}

/// Validate before creating an executable. The kernel independently validates
/// again while loading; these are deliberately tighter bounded package limits.
pub fn validate_elf(data: &[u8]) -> Result<()> {
    if data.len() < 64
        || data.len() > MAX_ARTIFACT
        || data.get(..7) != Some(b"\x7fELF\x02\x01\x01")
        || u16_at(data, 16)? != 2
        || u16_at(data, 18)? != 62
        || u32_at(data, 20)? != 1
        || u16_at(data, 52)? != 64
        || u16_at(data, 54)? != 56
    {
        return Err(Error::Elf);
    }
    let entry = u64_at(data, 24)?;
    let offset = usize::try_from(u64_at(data, 32)?).map_err(|_| Error::Elf)?;
    let count = usize::from(u16_at(data, 56)?);
    if count == 0
        || count > 16
        || offset
            .checked_add(count * 56)
            .is_none_or(|n| n > data.len())
    {
        return Err(Error::Elf);
    }
    let mut valid = false;
    let mut pages = 0;
    let mut ranges = [(0, 0); 16];
    for (index, range) in ranges.iter_mut().enumerate().take(count) {
        let header = offset + index * 56;
        let kind = u32_at(data, header)?;
        if matches!(kind, 2 | 3) {
            return Err(Error::Elf);
        }
        if kind != 1 {
            continue;
        }
        let flags = u32_at(data, header + 4)?;
        let off = u64_at(data, header + 8)?;
        let addr = u64_at(data, header + 16)?;
        let file = u64_at(data, header + 32)?;
        let memory = u64_at(data, header + 40)?;
        let align = u64_at(data, header + 48)?;
        if file > memory
            || off.checked_add(file).is_none_or(|n| n > data.len() as u64)
            || addr < 0x400000
            || addr.checked_add(memory).is_none_or(|n| n > 0x1000000)
            || flags & !7 != 0
            || flags & 3 == 3
            || !matches!(align, 0 | 1 | 4096)
            || (align > 1 && addr % align != off % align)
        {
            return Err(Error::Elf);
        }
        if memory == 0 {
            continue;
        }
        *range = (addr / 4096, (addr + memory).div_ceil(4096));
        pages += range.1 - range.0;
        valid |= flags & 1 != 0 && (addr..addr + file).contains(&entry);
    }
    for (i, &(start, end)) in ranges[..count].iter().enumerate() {
        if start != end && ranges[..i].iter().any(|&(s, e)| start < e && s < end) {
            return Err(Error::Elf);
        }
    }
    if !valid || pages > 480 {
        return Err(Error::Elf);
    }
    Ok(())
}

#[derive(Clone, Copy)]
pub struct Receipt<'a> {
    pub name: &'a str,
    pub version: &'a str,
    pub size: usize,
    pub digest: [u8; 32],
    pub installed: bool,
}

pub const STATE_MAGIC: &str = "MINIK-PKG-STATE-1\n";

pub struct State<'a> {
    pub receipts: [Option<Receipt<'a>>; MAX_PACKAGES],
    pub count: usize,
}

impl<'a> State<'a> {
    pub fn parse(text: &'a str) -> Result<Self> {
        if text.len() > MAX_STATE || !text.starts_with(STATE_MAGIC) || !text.ends_with('\n') {
            return Err(Error::State);
        }
        let mut state = Self {
            receipts: [None; MAX_PACKAGES],
            count: 0,
        };
        for line in text[STATE_MAGIC.len()..].lines() {
            let mut fields = line.split(' ');
            let installed = match fields.next() {
                Some("P") => false,
                Some("I") => true,
                _ => return Err(Error::State),
            };
            let name = fields.next().ok_or(Error::State)?;
            let version = fields.next().ok_or(Error::State)?;
            let size: usize = fields
                .next()
                .ok_or(Error::State)?
                .parse()
                .map_err(|_| Error::State)?;
            let digest = digest(fields.next().ok_or(Error::State)?)?;
            if fields.next().is_some()
                || !valid_name(name)
                || !valid_version(version)
                || !(64..=MAX_ARTIFACT).contains(&size)
            {
                return Err(Error::State);
            }
            let previous = state.receipts[..state.count]
                .iter()
                .position(|r| r.is_some_and(|r| r.name == name));
            if let Some(index) = previous {
                let old = state.receipts[index].ok_or(Error::State)?;
                if old.installed
                    || !installed
                    || old.version != version
                    || old.size != size
                    || old.digest != digest
                {
                    return Err(Error::State);
                }
                state.receipts[index] = Some(Receipt {
                    installed: true,
                    ..old
                });
            } else {
                if installed || state.count == MAX_PACKAGES {
                    return Err(Error::State);
                }
                state.receipts[state.count] = Some(Receipt {
                    name,
                    version,
                    size,
                    digest,
                    installed,
                });
                state.count += 1;
            }
        }
        Ok(state)
    }
}
