#![no_std]

use minik_json::{Document, Kind, Limits, Token, Value};

pub const MAX_PACKAGES: usize = 16;
pub const MAX_ARTIFACT: usize = 1024 * 1024;
pub const IO_WORKSPACE: usize = 64 * 1024;
pub const LEGACY_ARTIFACT: usize = 256 * 1024;
pub const MAX_CATALOG: usize = 16 * 1024;
pub const MAX_STATE: usize = 8192;
pub const TOKEN_COUNT: usize = 1536;
pub const MAX_DEPENDENCIES: usize = 4;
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
    UnknownDependency,
    VersionConflict,
    Cycle,
    DependencyLimit,
}

type Result<T> = core::result::Result<T, Error>;

impl From<minik_json::Error> for Error {
    fn from(_: minik_json::Error) -> Self {
        Self::Json
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dependency<'a> {
    pub name: &'a str,
    pub version: &'a str,
}

impl Dependency<'_> {
    pub const EMPTY: Self = Self {
        name: "",
        version: "",
    };
}

#[derive(Clone, Copy, Debug)]
pub struct Package<'a> {
    pub name: &'a str,
    pub version: &'a str,
    pub path: &'a str,
    pub size: usize,
    pub digest: [u8; 32],
    pub depends: [Dependency<'a>; MAX_DEPENDENCIES],
    pub dependency_count: usize,
}

impl Package<'_> {
    pub const EMPTY: Self = Self {
        name: "",
        version: "",
        path: "",
        size: 0,
        digest: [0; 32],
        depends: [Dependency::EMPTY; MAX_DEPENDENCIES],
        dependency_count: 0,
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
                depth: 6,
                tokens: TOKEN_COUNT,
                string_bytes: 96,
            },
        )?;
        let root = doc.root();
        fields(
            root,
            &["format", "arch", "abi", "serial", "expires", "packages"],
        )?;
        let format = member(root, "format")?.u64()?;
        if !matches!(format, 1 | 2)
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
            if format == 1 {
                fields(value, &["name", "version", "path", "size", "sha256"])?;
            } else {
                fields(
                    value,
                    &["name", "version", "path", "size", "sha256", "depends"],
                )?;
            }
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
            let mut depends = [Dependency::EMPTY; MAX_DEPENDENCIES];
            let mut dependency_count = 0;
            if format == 2 {
                let dependencies = member(value, "depends")?;
                if dependencies.kind() != Kind::Array {
                    return Err(Error::Schema);
                }
                for dependency in dependencies.children()? {
                    if dependency_count == MAX_DEPENDENCIES {
                        return Err(Error::DependencyLimit);
                    }
                    fields(dependency, &["name", "version"])?;
                    let name = string(member(dependency, "name")?)?;
                    let version = string(member(dependency, "version")?)?;
                    if !valid_name(name) || !valid_version(version) {
                        return Err(Error::Schema);
                    }
                    if depends[..dependency_count].iter().any(|d| d.name == name) {
                        return Err(Error::Duplicate);
                    }
                    depends[dependency_count] = Dependency { name, version };
                    dependency_count += 1;
                }
            }
            catalog.packages[catalog.count] = Package {
                name,
                version,
                path,
                size,
                digest: digest(string(member(value, "sha256")?)?)?,
                depends,
                dependency_count,
            };
            catalog.count += 1;
        }
        if catalog.count == 0 {
            return Err(Error::Schema);
        }
        Ok(catalog)
    }

    pub fn find(&self, name: &str) -> Result<usize> {
        self.packages[..self.count]
            .iter()
            .position(|p| p.name == name)
            .ok_or(Error::UnknownDependency)
    }

    /// One version per name, exact constraints, at most 16 vertices/64 edges.
    pub fn resolve(&self, roots: &[usize]) -> Result<Plan> {
        fn visit(
            catalog: &Catalog<'_>,
            index: usize,
            colors: &mut [u8; MAX_PACKAGES],
            plan: &mut Plan,
        ) -> Result<()> {
            if index >= catalog.count {
                return Err(Error::UnknownDependency);
            }
            match colors[index] {
                1 => return Err(Error::Cycle),
                2 => return Ok(()),
                _ => {}
            }
            colors[index] = 1;
            let package = catalog.packages[index];
            for dependency in &package.depends[..package.dependency_count] {
                let child = catalog.find(dependency.name)?;
                if catalog.packages[child].version != dependency.version {
                    return Err(Error::VersionConflict);
                }
                visit(catalog, child, colors, plan)?;
            }
            colors[index] = 2;
            if plan.count == MAX_PACKAGES {
                return Err(Error::DependencyLimit);
            }
            plan.indices[plan.count] = index;
            plan.count += 1;
            Ok(())
        }
        let mut plan = Plan {
            indices: [0; MAX_PACKAGES],
            count: 0,
        };
        let mut colors = [0; MAX_PACKAGES];
        for &root in roots {
            visit(self, root, &mut colors, &mut plan)?;
        }
        Ok(plan)
    }
}

pub struct Plan {
    pub indices: [usize; MAX_PACKAGES],
    pub count: usize,
}

pub fn compare_versions(a: &str, b: &str) -> Result<core::cmp::Ordering> {
    if !valid_version(a) || !valid_version(b) {
        return Err(Error::Version);
    }
    let mut left = a.split('.');
    let mut right = b.split('.');
    for _ in 0..3 {
        let a: u32 = left
            .next()
            .ok_or(Error::Version)?
            .parse()
            .map_err(|_| Error::Version)?;
        let b: u32 = right
            .next()
            .ok_or(Error::Version)?
            .parse()
            .map_err(|_| Error::Version)?;
        let order = a.cmp(&b);
        if order != core::cmp::Ordering::Equal {
            return Ok(order);
        }
    }
    Ok(core::cmp::Ordering::Equal)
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
    let offset = usize::try_from(u64_at(data, 32)?).map_err(|_| Error::Elf)?;
    let count = usize::from(u16_at(data, 56)?);
    let end = offset.checked_add(count * 56).ok_or(Error::Elf)?;
    validate_elf_headers(
        data.get(..64).ok_or(Error::Elf)?,
        data.get(offset..end).ok_or(Error::Elf)?,
        data.len(),
    )
}

/// The same bounded layout checks for streamed artifacts, without their payload bytes.
pub fn validate_elf_headers(data: &[u8], table: &[u8], length: usize) -> Result<()> {
    if data.len() != 64
        || !(64..=MAX_ARTIFACT).contains(&length)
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
        || offset.checked_add(count * 56).is_none_or(|n| n > length)
        || table.len() != count * 56
    {
        return Err(Error::Elf);
    }
    let mut valid = false;
    let mut pages = 0;
    let mut ranges = [(0, 0); 16];
    for (index, range) in ranges.iter_mut().enumerate().take(count) {
        let header = index * 56;
        let kind = u32_at(table, header)?;
        if matches!(kind, 2 | 3) {
            return Err(Error::Elf);
        }
        if kind != 1 {
            continue;
        }
        let flags = u32_at(table, header + 4)?;
        let off = u64_at(table, header + 8)?;
        let addr = u64_at(table, header + 16)?;
        let file = u64_at(table, header + 32)?;
        let memory = u64_at(table, header + 40)?;
        let align = u64_at(table, header + 48)?;
        if file > memory
            || off.checked_add(file).is_none_or(|n| n > length as u64)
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Receipt<'a> {
    pub name: &'a str,
    pub version: &'a str,
    pub size: usize,
    pub digest: [u8; 32],
    pub installed: bool,
    pub depends: [Dependency<'a>; MAX_DEPENDENCIES],
    pub dependency_count: usize,
}

pub const STATE_MAGIC: &str = "MINIK-PKG-STATE-1\n";
pub const SNAPSHOT_MAGIC: &str = "MINIK-PKG-STATE-2\n";

pub struct State<'a> {
    pub receipts: [Option<Receipt<'a>>; MAX_PACKAGES],
    pub count: usize,
}

impl<'a> State<'a> {
    pub fn parse(text: &'a str) -> Result<Self> {
        let snapshot = text.starts_with(SNAPSHOT_MAGIC);
        let magic = if snapshot {
            SNAPSHOT_MAGIC
        } else {
            STATE_MAGIC
        };
        if text.len() > MAX_STATE || !text.starts_with(magic) || !text.ends_with('\n') {
            return Err(Error::State);
        }
        let mut state = Self {
            receipts: [None; MAX_PACKAGES],
            count: 0,
        };
        for line in text[magic.len()..].lines() {
            let mut fields = line.split(' ');
            let installed = match fields.next() {
                Some("P") => false,
                Some("I") if !snapshot => true,
                Some("R") if snapshot => true,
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
            let mut depends = [Dependency::EMPTY; MAX_DEPENDENCIES];
            let mut dependency_count = 0;
            if snapshot {
                let list = fields.next().ok_or(Error::State)?;
                if list != "-" {
                    for pair in list.split(',') {
                        let (name, version) = pair.split_once('@').ok_or(Error::State)?;
                        if dependency_count == MAX_DEPENDENCIES
                            || !valid_name(name)
                            || !valid_version(version)
                            || depends[..dependency_count].iter().any(|d| d.name == name)
                        {
                            return Err(Error::State);
                        }
                        depends[dependency_count] = Dependency { name, version };
                        dependency_count += 1;
                    }
                }
            }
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
                if snapshot
                    || old.installed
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
                if (!snapshot && installed) || state.count == MAX_PACKAGES {
                    return Err(Error::State);
                }
                state.receipts[state.count] = Some(Receipt {
                    name,
                    version,
                    size,
                    digest,
                    installed,
                    depends,
                    dependency_count,
                });
                state.count += 1;
            }
        }
        Ok(state)
    }

    pub fn find(&self, name: &str) -> Option<Receipt<'a>> {
        self.receipts[..self.count]
            .iter()
            .flatten()
            .find(|r| r.name == name)
            .copied()
    }

    pub fn check_dependencies(&self) -> Result<()> {
        for receipt in self.receipts[..self.count]
            .iter()
            .flatten()
            .filter(|r| r.installed)
        {
            for dependency in &receipt.depends[..receipt.dependency_count] {
                let installed = self.find(dependency.name).ok_or(Error::UnknownDependency)?;
                if !installed.installed || installed.version != dependency.version {
                    return Err(Error::VersionConflict);
                }
            }
        }
        Ok(())
    }
}

impl<'a> From<Package<'a>> for Receipt<'a> {
    fn from(package: Package<'a>) -> Self {
        Self {
            name: package.name,
            version: package.version,
            size: package.size,
            digest: package.digest,
            installed: true,
            depends: package.depends,
            dependency_count: package.dependency_count,
        }
    }
}

pub const TRANSACTION_MAGIC: &str = "MINIK-PKG-TXN-1\n";
pub const MAX_TRANSACTION: usize = 2 * MAX_STATE + 128;

pub struct Transaction<'a> {
    pub name: &'a str,
    pub before: &'a str,
    pub after: &'a str,
    pub old: Option<Receipt<'a>>,
    pub new: Option<Receipt<'a>>,
}

impl<'a> Transaction<'a> {
    pub fn parse(input: &'a str) -> Result<Self> {
        if input.len() > MAX_TRANSACTION {
            return Err(Error::State);
        }
        let body = input.strip_prefix(TRANSACTION_MAGIC).ok_or(Error::State)?;
        let (name, body) = body.split_once('\n').ok_or(Error::State)?;
        if !valid_name(name) {
            return Err(Error::State);
        }
        let (before, after) = body.split_once("\n\n").ok_or(Error::State)?;
        // The delimiter consumes the old snapshot's final newline.
        let before = &body[..before.len() + 1];
        let previous = State::parse(before)?;
        let next = State::parse(after)?;
        let old = previous.find(name);
        let new = next.find(name);
        if old == new
            || new.is_some_and(|r| !r.installed)
            || (new.is_none() && !old.is_some_and(|r| r.installed))
        {
            return Err(Error::State);
        }
        for state in [&previous, &next] {
            for receipt in state.receipts[..state.count].iter().flatten() {
                if receipt.name != name && previous.find(receipt.name) != next.find(receipt.name) {
                    return Err(Error::State);
                }
            }
        }
        Ok(Self {
            name,
            before,
            after,
            old,
            new,
        })
    }
}
