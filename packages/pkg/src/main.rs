#![no_std]
#![no_main]

use core::fmt::{self, Write};
use minik_json::Token;
use minik_pkg::{
    Catalog, Package, Receipt, State, MAX_ARTIFACT, MAX_CATALOG, MAX_STATE, STATE_MAGIC,
    TOKEN_COUNT,
};
use minik_user::{self as os, buffer::Buffer};
os::entry!(main);

include!(concat!(env!("OUT_DIR"), "/config.rs"));
const KEY: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/publisher.der"));
const DIRECTORY: &str = "/data/apps";
const LOCK: &str = "/data/apps/.lock";
const CATALOG: &str = "/data/apps/.catalog";
const STATE: &str = "/data/apps/.state";
const BUNDLE_MAGIC: &[u8] = b"MINIK-PKG-CATALOG-1\n";

#[derive(Debug)]
enum Error {
    System(i64),
    Http(os::http::Error),
    Format(minik_pkg::Error),
    Policy(&'static str),
}
type Result<T> = core::result::Result<T, Error>;
impl From<i64> for Error {
    fn from(value: i64) -> Self {
        Self::System(value)
    }
}
impl From<os::http::Error> for Error {
    fn from(value: os::http::Error) -> Self {
        Self::Http(value)
    }
}
impl From<minik_pkg::Error> for Error {
    fn from(value: minik_pkg::Error) -> Self {
        Self::Format(value)
    }
}
impl From<fmt::Error> for Error {
    fn from(_: fmt::Error) -> Self {
        Self::Policy("bounded text buffer exceeded")
    }
}
impl fmt::Display for Error {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::System(e) => write!(out, "{} ({})", os::error_message(*e), e),
            Self::Http(e) => write!(out, "{e}"),
            Self::Format(e) => write!(out, "invalid package metadata: {e:?}"),
            Self::Policy(e) => out.write_str(e),
        }
    }
}

struct File(u64);
impl File {
    fn open(path: &str, flags: u64) -> Result<Self> {
        Ok(Self(os::open(path, flags)?))
    }
    fn close(mut self) -> Result<()> {
        let result = os::close(self.0);
        self.0 = u64::MAX;
        result.map_err(Error::from)
    }
}
impl Drop for File {
    fn drop(&mut self) {
        if self.0 != u64::MAX {
            if let Err(error) = os::close(self.0) {
                os::eprintln!("pkg: close: {} ({})", os::error_message(error), error);
            }
        }
    }
}

fn pages(size: usize) -> Result<&'static mut [u8]> {
    let count = size.div_ceil(os::PAGE_SIZE);
    let pointer = os::allocate_pages(count)?;
    Ok(unsafe { core::slice::from_raw_parts_mut(pointer, size) })
}

fn exists(path: &str) -> Result<bool> {
    match os::control::stat(path) {
        Ok(_) => Ok(true),
        Err(os::NOT_FOUND) => Ok(false),
        Err(e) => Err(e.into()),
    }
}

fn safe(path: &str, directory: bool, executable: bool) -> Result<os::FileStat> {
    let stat = os::control::stat(path)?;
    if stat.kind != if directory { 1 } else { 0 }
        || stat.uid != 0
        || stat.mode & 0o022 != 0
        || (!directory && !executable && stat.mode & 0o111 != 0)
    {
        return Err(Error::Policy(
            "unsafe path type, owner or permissions in /data/apps",
        ));
    }
    Ok(stat)
}

fn setup(mutate: bool) -> Result<File> {
    if mutate && os::control::identity()?.uid != 0 {
        return Err(Error::Policy("update/install requires uid 0"));
    }
    let storage = os::storage_info()?;
    if storage.error != 0 {
        return Err(Error::System(storage.error));
    }
    if storage.mounted == 0 {
        return Err(Error::System(os::FS_UNMOUNTED));
    }
    if mutate && storage.readonly != 0 {
        return Err(Error::System(os::READ_ONLY));
    }
    if storage.file_capacity != 2 * 1024 * 1024 {
        return Err(Error::Policy(
            "pkg requires an explicitly upgraded MinikFSv3 disk",
        ));
    }
    // The persistent mount itself must not permit untrusted replacement of apps.
    safe("/data", true, false)?;
    if mutate && !exists(DIRECTORY)? {
        os::create(DIRECTORY, true)?;
    }
    safe(DIRECTORY, true, false)?;
    if mutate && !exists(LOCK)? {
        os::create(LOCK, false)?;
    }
    safe(LOCK, false, false)?;
    let file = File::open(LOCK, os::OPEN_READ)?;
    // Generic advisory inode lock; shared open-file-description lifetime.
    os::control::fd_lock(file.0, os::LOCK_EXCLUSIVE)?;
    Ok(file)
}

fn read_file<'a>(path: &str, buffer: &'a mut [u8], executable: bool) -> Result<&'a [u8]> {
    let stat = safe(path, false, executable)?;
    let length = usize::try_from(stat.size).map_err(|_| Error::Policy("file too large"))?;
    if length > buffer.len() {
        return Err(Error::Policy("file exceeds package bound"));
    }
    let file = File::open(path, os::OPEN_READ)?;
    let mut offset = 0;
    while offset < length {
        let end = (offset + 4096).min(length);
        let count = os::read(file.0, &mut buffer[offset..end])?;
        if count == 0 {
            return Err(Error::Policy("truncated file"));
        }
        offset += count;
    }
    let mut extra = [0; 1];
    if os::read(file.0, &mut extra)? != 0 {
        return Err(Error::Policy("file changed while reading"));
    }
    file.close()?;
    Ok(&buffer[..length])
}

fn write_file(path: &str, data: &[u8], append: bool) -> Result<()> {
    safe(path, false, false)?;
    let flags = os::OPEN_WRITE
        | if append {
            os::OPEN_APPEND
        } else {
            os::OPEN_TRUNCATE
        };
    let file = File::open(path, flags)?;
    for chunk in data.chunks(4096) {
        os::write_all(file.0, chunk)?;
    }
    file.close()
}

fn create_private(path: &str) -> Result<()> {
    os::create(path, false)?;
    os::control::chmod(path, 0o600)?;
    Ok(())
}

fn now() -> Result<u64> {
    let value = unsafe { os::raw_syscall(os::UNIX_TIME, 0, 0, 0, 0) };
    u64::try_from(value).map_err(|_| Error::System(value))
}

fn text(data: &[u8]) -> Result<&str> {
    core::str::from_utf8(data).map_err(|_| Error::Policy("metadata is not UTF-8"))
}

fn url(path: &str) -> Result<Buffer<768>> {
    let mut output = Buffer::default();
    write!(output, "{REPOSITORY}{path}")?;
    Ok(output)
}

fn bundle<'a>(data: &'a [u8], tokens: &mut [Token], check_expiry: bool) -> Result<Catalog<'a>> {
    if !data.starts_with(BUNDLE_MAGIC) {
        return Err(Error::Policy(
            "catalog cache invalid; refusing unsigned fallback",
        ));
    }
    let start = BUNDLE_MAGIC.len();
    let len = usize::from(
        *data
            .get(start)
            .ok_or(Error::Policy("truncated catalog signature"))?,
    );
    if !(8..=72).contains(&len) || data.len() < start + 1 + len {
        return Err(Error::Policy("invalid catalog signature size"));
    }
    let signature = &data[start + 1..start + 1 + len];
    let catalog = &data[start + 1 + len..];
    os::crypto::verify_p256(KEY, catalog, signature)
        .map_err(|_| Error::Policy("catalog signature rejected by pinned publisher key"))?;
    // Old serial is needed even when its catalog has expired.
    let timestamp = if check_expiry {
        now()?
    } else {
        // Parsing without expiry is intentionally not exposed: extract using the
        // strict schema at expiry-1, then still enforce expiry on every use.
        let doc =
            minik_json::Document::parse(text(catalog)?, tokens, minik_json::Limits::default())
                .map_err(|_| Error::Policy("invalid previous catalog"))?;
        doc.root()
            .member("expires")
            .map_err(|_| Error::Policy("invalid previous catalog"))?
            .ok_or(Error::Policy("invalid previous catalog"))?
            .u64()
            .map_err(|_| Error::Policy("invalid previous catalog"))?
            .checked_sub(1)
            .ok_or(Error::Policy("invalid previous catalog"))?
    };
    Ok(Catalog::parse(text(catalog)?, tokens, timestamp)?)
}

fn update() -> Result<i32> {
    let lock = setup(true)?;
    let mut tokens = [Token::EMPTY; TOKEN_COUNT];
    let cached = pages(MAX_CATALOG + 128)?;
    let old = if exists(CATALOG)? {
        bundle(read_file(CATALOG, cached, false)?, &mut tokens, false)?.serial
    } else {
        0
    };
    let mut client = os::http::Client::new()?;
    let response = client.get(url("catalog.sig")?.text())?;
    if response.status != 200 || !(8..=72).contains(&response.body().len()) {
        return Err(Error::Policy("catalog signature HTTP status/size rejected"));
    }
    let mut signature = [0; 72];
    let signature_len = response.body().len();
    signature[..signature_len].copy_from_slice(response.body());
    let response = client.get(url("catalog.json")?.text())?;
    if response.status != 200 || response.body().len() > MAX_CATALOG {
        return Err(Error::Policy("catalog HTTP status/size rejected"));
    }
    let catalog_bytes = response.body();
    os::crypto::verify_p256(KEY, catalog_bytes, &signature[..signature_len])
        .map_err(|_| Error::Policy("catalog signature rejected by pinned publisher key"))?;
    let catalog = Catalog::parse(text(catalog_bytes)?, &mut tokens, now()?)?;
    if catalog.serial < old {
        return Err(Error::Policy("catalog rollback rejected"));
    }
    let count = catalog.count;
    let mut offset = BUNDLE_MAGIC.len();
    cached[..offset].copy_from_slice(BUNDLE_MAGIC);
    cached[offset] = signature_len as u8;
    offset += 1;
    cached[offset..offset + signature_len].copy_from_slice(&signature[..signature_len]);
    offset += signature_len;
    cached[offset..offset + catalog_bytes.len()].copy_from_slice(catalog_bytes);
    let length = offset + catalog_bytes.len();
    if !exists(CATALOG)? {
        create_private(CATALOG)?;
    }
    write_file(CATALOG, &cached[..length], false)?;
    os::control::chmod(CATALOG, 0o644)?;
    // Readback, not a power-loss durability guarantee.
    bundle(read_file(CATALOG, cached, false)?, &mut tokens, true)?;
    lock.close()?;
    os::println!("pkg: updated signed catalog ({count} packages)");
    Ok(0)
}

fn app_path(name: &str) -> Result<Buffer<64>> {
    if !minik_pkg::valid_name(name) {
        return Err(Error::Policy("invalid package name"));
    }
    let mut path = Buffer::default();
    write!(path, "{DIRECTORY}/{name}")?;
    Ok(path)
}

fn load_state<'a>(buffer: &'a mut [u8]) -> Result<State<'a>> {
    if !exists(STATE)? {
        return State::parse(STATE_MAGIC).map_err(Error::from);
    }
    Ok(State::parse(text(read_file(STATE, buffer, false)?)?)?)
}

fn receipt_line(package: Package<'_>, installed: bool) -> Result<Buffer<192>> {
    let mut line = Buffer::default();
    write!(
        line,
        "{} {} {} {} ",
        if installed { 'I' } else { 'P' },
        package.name,
        package.version,
        package.size
    )?;
    for byte in package.digest {
        write!(line, "{byte:02x}")?;
    }
    writeln!(line)?;
    Ok(line)
}

fn append_receipt(package: Package<'_>, installed: bool, state_buffer: &mut [u8]) -> Result<()> {
    if !exists(STATE)? {
        create_private(STATE)?;
        write_file(STATE, STATE_MAGIC.as_bytes(), false)?;
        os::control::chmod(STATE, 0o644)?;
    }
    let line = receipt_line(package, installed)?;
    let stat = safe(STATE, false, false)?;
    if stat.size + line.bytes().len() as u64 > MAX_STATE as u64 {
        return Err(Error::Policy("receipt journal full"));
    }
    write_file(STATE, line.bytes(), true)?;
    load_state(state_buffer)?;
    Ok(())
}

fn verify(data: &[u8], size: usize, digest: &[u8; 32]) -> Result<()> {
    if data.len() != size || &os::crypto::sha256(data)? != digest {
        return Err(Error::Policy("payload size or SHA-256 mismatch"));
    }
    minik_pkg::validate_elf(data)?;
    Ok(())
}

fn install(name: &str) -> Result<i32> {
    let lock = setup(true)?;
    let cache = pages(MAX_CATALOG + 128)?;
    let mut tokens = [Token::EMPTY; TOKEN_COUNT];
    let catalog = bundle(read_file(CATALOG, cache, false)?, &mut tokens, true)?;
    let package = *catalog.packages[..catalog.count]
        .iter()
        .find(|p| p.name == name)
        .ok_or(Error::Policy("package not found; run pkg update/search"))?;
    let state_buffer = pages(MAX_STATE)?;
    let state = load_state(state_buffer)?;
    let previous = state.receipts[..state.count]
        .iter()
        .flatten()
        .find(|r| r.name == name)
        .copied();
    let path = app_path(name)?;
    let io = pages(MAX_ARTIFACT)?;
    if let Some(old) = previous {
        if old.version != package.version
            || old.size != package.size
            || old.digest != package.digest
        {
            return Err(Error::Policy(
                "upgrades or conflicting pending versions are not supported",
            ));
        }
        if old.installed {
            verify(read_file(path.text(), io, true)?, old.size, &old.digest)?;
            if safe(path.text(), false, true)?.mode != 0o555 {
                return Err(Error::Policy("installed executable permissions changed"));
            }
            os::println!("pkg: {} {} already installed", name, old.version);
            lock.close()?;
            return Ok(0);
        }
    } else {
        if state.count == minik_pkg::MAX_PACKAGES {
            return Err(Error::Policy("package capacity exhausted (16)"));
        }
        if exists(path.text())? {
            return Err(Error::Policy("refusing to overwrite an unowned file"));
        }
    }
    let mut client = os::http::Client::new()?;
    let response = client.get(url(package.path)?.text())?;
    if response.status != 200 {
        return Err(Error::Policy("payload HTTP status rejected"));
    }
    verify(response.body(), package.size, &package.digest)?;
    // Reserve ownership before writing; an interrupted pending package may be retried.
    if previous.is_none() {
        append_receipt(package, false, state_buffer)?;
    }
    if !exists(path.text())? {
        create_private(path.text())?;
    }
    safe(path.text(), false, true)?;
    os::control::chmod(path.text(), 0o600)?;
    write_file(path.text(), response.body(), false)?;
    verify(
        read_file(path.text(), io, false)?,
        package.size,
        &package.digest,
    )?;
    os::control::chmod(path.text(), 0o555)?;
    append_receipt(package, true, state_buffer)?;
    lock.close()?;
    os::println!(
        "pkg: installed {} {} ({} bytes)",
        name,
        package.version,
        package.size
    );
    Ok(0)
}

fn search(query: &str) -> Result<i32> {
    let lock = setup(false)?;
    let cache = pages(MAX_CATALOG + 128)?;
    let mut tokens = [Token::EMPTY; TOKEN_COUNT];
    let catalog = bundle(read_file(CATALOG, cache, false)?, &mut tokens, true)?;
    for package in &catalog.packages[..catalog.count] {
        if package.name.contains(query) {
            os::println!(
                "{} {} {} bytes",
                package.name,
                package.version,
                package.size
            );
        }
    }
    lock.close()?;
    Ok(0)
}

fn installed(name: Option<&str>, arguments: &str) -> Result<i32> {
    let lock = setup(false)?;
    let state_buffer = pages(MAX_STATE)?;
    let state = load_state(state_buffer)?;
    let io = pages(MAX_ARTIFACT)?;
    let mut selected: Option<Receipt<'_>> = None;
    for receipt in state.receipts[..state.count].iter().flatten() {
        if let Some(name) = name {
            if receipt.name != name {
                continue;
            }
        }
        if !receipt.installed {
            if name.is_some() {
                return Err(Error::Policy("package is pending, retry pkg install NAME"));
            }
            os::println!(
                "{} {} pending (not installed)",
                receipt.name,
                receipt.version
            );
            continue;
        }
        let path = app_path(receipt.name)?;
        verify(
            read_file(path.text(), io, true)?,
            receipt.size,
            &receipt.digest,
        )?;
        if safe(path.text(), false, true)?.mode != 0o555 {
            return Err(Error::Policy("installed executable permissions changed"));
        }
        if name.is_some() {
            selected = Some(*receipt);
        } else {
            os::println!("{} {} installed", receipt.name, receipt.version);
        }
    }
    if name.is_some() {
        let receipt = selected.ok_or(Error::Policy("package is not installed"))?;
        let mut command = Buffer::<{ os::MAX_ARGS }>::default();
        write!(command, "{}{arguments}", app_path(receipt.name)?.text())?;
        // Hold the cooperative lock through spawn, not through the app lifetime.
        let pid = os::spawn_io(command.text(), [0, 1, 2])?;
        lock.close()?;
        return Ok(os::wait(pid)?);
    }
    lock.close()?;
    Ok(0)
}

fn execute() -> Result<i32> {
    if TESTING {
        os::eprintln!("pkg: TEST REPOSITORY/TRUST (not for production)");
    }
    let mut buffer = [0; os::MAX_ARGS];
    let args = os::args(&mut buffer)?;
    let mut parts = args.split_whitespace();
    parts.next();
    let command = parts.next();
    match command {
        Some("update") if parts.next().is_none() => update(),
        Some("list") if parts.next().is_none() => installed(None, ""),
        Some("search") => {
            let query = parts.next().unwrap_or("");
            if parts.next().is_some() {
                return Err(Error::Policy("usage: pkg search [QUERY]"));
            }
            search(query)
        }
        Some("install") => {
            let name = parts
                .next()
                .filter(|n| minik_pkg::valid_name(n))
                .ok_or(Error::Policy("usage: pkg install NAME"))?;
            if parts.next().is_some() {
                return Err(Error::Policy("usage: pkg install NAME"));
            }
            install(name)
        }
        Some("run") => {
            let name = parts
                .next()
                .filter(|n| minik_pkg::valid_name(n))
                .ok_or(Error::Policy("usage: pkg run NAME [ARGS]"))?;
            let start = name.as_ptr() as usize - args.as_ptr() as usize + name.len();
            installed(Some(name), &args[start..])
        }
        _ => Err(Error::Policy(
            "usage: pkg update | search [QUERY] | install NAME | list | run NAME [ARGS]",
        )),
    }
}

fn main() -> i32 {
    match execute() {
        Ok(code) => code,
        Err(error) => {
            os::eprintln!("pkg: {error}");
            1
        }
    }
}
