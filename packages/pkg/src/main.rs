#![no_std]
#![no_main]

use core::fmt::{self, Write};
use minik_json::Token;
use minik_pkg::{
    Catalog, Package, Receipt, State, Transaction, IO_WORKSPACE, LEGACY_ARTIFACT, MAX_ARTIFACT,
    MAX_CATALOG, MAX_PACKAGES, MAX_STATE, MAX_TRANSACTION, SNAPSHOT_MAGIC, STATE_MAGIC,
    TOKEN_COUNT, TRANSACTION_MAGIC,
};
use minik_user::{self as os, buffer::Buffer};
os::entry!(main);

include!(concat!(env!("OUT_DIR"), "/config.rs"));
const KEY: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/publisher.der"));
const DIRECTORY: &str = "/data/apps";
const LOCK: &str = "/data/apps/.lock";
const CATALOG: &str = "/data/apps/.catalog";
const STATE: &str = "/data/apps/.state";
const STAGE: &str = "/data/apps/.stage";
const INTENT: &str = "/data/apps/.txn";
const INTENT_NEW: &str = "/data/apps/.txn-new";
const STATE_NEW: &str = "/data/apps/.state-new";
const CATALOG_NEW: &str = "/data/apps/.catalog-new";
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
fn signature_error(error: os::http::Error) -> Error {
    match error {
        os::http::Error::TlsPlatform(..) => Error::Http(error),
        _ => Error::Policy("catalog signature rejected by pinned publisher key"),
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

fn tokens() -> Result<&'static mut [Token]> {
    let memory = pages(TOKEN_COUNT * core::mem::size_of::<Token>())?;
    let tokens = unsafe {
        core::slice::from_raw_parts_mut(memory.as_mut_ptr().cast::<Token>(), TOKEN_COUNT)
    };
    tokens.fill(Token::EMPTY);
    Ok(tokens)
}

fn v4() -> Result<bool> {
    match os::rename(LOCK, LOCK) {
        Ok(()) => Ok(true),
        Err(os::FS_VERSION) => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn require_v4() -> Result<()> {
    if !v4()? {
        return Err(Error::Policy("upgrade/remove/recover and dependency transactions require explicitly provisioned MinikFSv4; no automatic migration"));
    }
    Ok(())
}

fn no_transaction() -> Result<()> {
    if exists(INTENT)? {
        return Err(Error::Policy(
            "interrupted package transaction; run pkg recover as uid 0",
        ));
    }
    Ok(())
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
        return Err(Error::Policy("package mutation requires uid 0"));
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
            "pkg requires an explicitly provisioned MinikFSv3/v4 disk",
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

fn replace_private(path: &str, data: &[u8], executable: bool) -> Result<()> {
    if exists(path)? {
        safe(path, false, executable)?;
        os::control::chmod(path, 0o600)?;
    } else {
        create_private(path)?;
    }
    write_file(path, data, false)
}

fn discard(path: &str, executable: bool) -> Result<()> {
    if exists(path)? {
        safe(path, false, executable)?;
        os::unlink(path)?;
    }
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
    os::crypto::verify_p256(KEY, catalog, signature).map_err(signature_error)?;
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
    no_transaction()?;
    let tokens = tokens()?;
    let cached = pages(MAX_CATALOG + 128)?;
    let old = if exists(CATALOG)? {
        bundle(read_file(CATALOG, cached, false)?, tokens, false)?.serial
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
        .map_err(signature_error)?;
    let catalog = Catalog::parse(text(catalog_bytes)?, tokens, now()?)?;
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
    if v4()? {
        replace_private(CATALOG_NEW, &cached[..length], false)?;
        os::control::chmod(CATALOG_NEW, 0o644)?;
        bundle(read_file(CATALOG_NEW, cached, false)?, tokens, true)?;
        phase("catalog-staged")?;
        os::rename(CATALOG_NEW, CATALOG)?;
        phase("catalog")?;
    } else {
        if !exists(CATALOG)? {
            create_private(CATALOG)?;
        }
        write_file(CATALOG, &cached[..length], false)?;
    }
    os::control::chmod(CATALOG, 0o644)?;
    // Readback, not a power-loss durability guarantee.
    bundle(read_file(CATALOG, cached, false)?, tokens, true)?;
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

fn load_state(buffer: &mut [u8]) -> Result<State<'_>> {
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

fn read_exact(fd: u64, bytes: &mut [u8]) -> Result<()> {
    let mut offset = 0;
    while offset < bytes.len() {
        let count = os::read(fd, &mut bytes[offset..])?;
        if count == 0 {
            return Err(Error::Policy("truncated file"));
        }
        offset += count;
    }
    Ok(())
}

fn verify_file(path: &str, size: usize, digest: &[u8; 32], io: &mut [u8]) -> Result<()> {
    if io.len() < 16 * 56 {
        return Err(Error::Policy("verification workspace too small"));
    }
    let stat = safe(path, false, true)?;
    if stat.size != size as u64 || !(64..=MAX_ARTIFACT).contains(&size) {
        return Err(Error::Policy("payload size or SHA-256 mismatch"));
    }
    let file = File::open(path, os::OPEN_READ)?;
    if os::control::fstat(file.0)?.node != stat.node {
        return Err(Error::Policy("file changed while opening"));
    }
    let mut hash = os::crypto::Sha256::new()?;
    let mut remaining = size;
    while remaining != 0 {
        let end = remaining.min(io.len());
        let count = os::read(file.0, &mut io[..end])?;
        if count == 0 {
            return Err(Error::Policy("truncated file"));
        }
        hash.update(&io[..count])?;
        remaining -= count;
    }
    let mut extra = [0; 1];
    if os::read(file.0, &mut extra)? != 0 || &hash.finish()? != digest {
        return Err(Error::Policy("payload size or SHA-256 mismatch"));
    }
    os::seek(file.0, 0, 0)?;
    let mut header = [0; 64];
    read_exact(file.0, &mut header)?;
    let offset = u64::from_le_bytes(header[32..40].try_into().unwrap());
    let count = usize::from(u16::from_le_bytes(header[56..58].try_into().unwrap()));
    if count == 0
        || count > 16
        || offset
            .checked_add((count * 56) as u64)
            .is_none_or(|end| end > size as u64)
    {
        return Err(Error::Policy("invalid ELF header table"));
    }
    os::seek(file.0, offset as i64, 0)?;
    let table = &mut io[..count * 56];
    read_exact(file.0, table)?;
    minik_pkg::validate_elf_headers(&header, table, size)?;
    let after = safe(path, false, true)?;
    let fd_stat = os::control::fstat(file.0)?;
    if after.node != stat.node
        || after.size != stat.size
        || after.mode != stat.mode
        || fd_stat.node != stat.node
        || fd_stat.size != stat.size
    {
        return Err(Error::Policy("file changed while verifying"));
    }
    file.close()
}

fn download_stage(input: &str, size: usize, digest: &[u8; 32], io: &mut [u8]) -> Result<()> {
    no_transaction()?;
    if exists(STAGE)? {
        safe(STAGE, false, true)?;
        os::control::chmod(STAGE, 0o600)?;
    } else {
        create_private(STAGE)?;
    }
    let result = (|| {
        let file = File::open(STAGE, os::OPEN_WRITE | os::OPEN_TRUNCATE)?;
        let mut hash = os::crypto::Sha256::new()?;
        let length = os::http::stream_get(input, size, |bytes| {
            os::write_all(file.0, bytes)?;
            hash.update(bytes)
        })?;
        file.close()?;
        if length != size || &hash.finish()? != digest {
            return Err(Error::Policy("payload size or SHA-256 mismatch"));
        }
        verify_file(STAGE, size, digest, io)?;
        os::control::chmod(STAGE, 0o555)?;
        Ok(())
    })();
    if result.is_err() {
        if let Err(error) = discard(STAGE, true) {
            os::eprintln!("pkg: failed download cleanup: {error}");
        }
    }
    result
}

fn legacy_install(name: &str) -> Result<i32> {
    let lock = setup(true)?;
    no_transaction()?;
    let cache = pages(MAX_CATALOG + 128)?;
    let tokens = tokens()?;
    let catalog = bundle(read_file(CATALOG, cache, false)?, tokens, true)?;
    let package = *catalog.packages[..catalog.count]
        .iter()
        .find(|p| p.name == name)
        .ok_or(Error::Policy("package not found; run pkg update/search"))?;
    if package.size > LEGACY_ARTIFACT {
        return Err(Error::Policy(
            "large artifacts require MinikFSv4 verified staging",
        ));
    }
    if package.dependency_count != 0 {
        require_v4()?;
    }
    let state_buffer = pages(MAX_STATE)?;
    let state = load_state(state_buffer)?;
    let previous = state.receipts[..state.count]
        .iter()
        .flatten()
        .find(|r| r.name == name)
        .copied();
    let path = app_path(name)?;
    let io = pages(LEGACY_ARTIFACT)?;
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

struct Text<'a> {
    bytes: &'a mut [u8],
    length: usize,
}

impl Write for Text<'_> {
    fn write_str(&mut self, value: &str) -> fmt::Result {
        let end = self.length.checked_add(value.len()).ok_or(fmt::Error)?;
        self.bytes
            .get_mut(self.length..end)
            .ok_or(fmt::Error)?
            .copy_from_slice(value.as_bytes());
        self.length = end;
        Ok(())
    }
}

fn snapshot(state: &State<'_>, output: &mut [u8]) -> Result<usize> {
    let mut out = Text {
        bytes: output,
        length: 0,
    };
    out.write_str(SNAPSHOT_MAGIC)?;
    for r in state.receipts[..state.count].iter().flatten() {
        write!(
            out,
            "{} {} {} {} ",
            if r.installed { 'R' } else { 'P' },
            r.name,
            r.version,
            r.size
        )?;
        for byte in r.digest {
            write!(out, "{byte:02x}")?;
        }
        out.write_char(' ')?;
        if r.dependency_count == 0 {
            out.write_char('-')?;
        }
        for (index, dependency) in r.depends[..r.dependency_count].iter().enumerate() {
            if index != 0 {
                out.write_char(',')?;
            }
            write!(out, "{}@{}", dependency.name, dependency.version)?;
        }
        out.write_char('\n')?;
    }
    State::parse(text(&out.bytes[..out.length])?)?;
    Ok(out.length)
}

fn change<'a>(state: &mut State<'a>, name: &str, receipt: Option<Receipt<'a>>) -> Result<()> {
    let position = state.receipts[..state.count]
        .iter()
        .position(|r| r.is_some_and(|r| r.name == name));
    match (position, receipt) {
        (Some(index), Some(receipt)) => state.receipts[index] = Some(receipt),
        (Some(index), None) => {
            state.receipts[index..state.count].rotate_left(1);
            state.count -= 1;
            state.receipts[state.count] = None;
        }
        (None, Some(receipt)) if state.count < MAX_PACKAGES => {
            state.receipts[state.count] = Some(receipt);
            state.count += 1;
        }
        _ => return Err(Error::Policy("package missing or capacity exhausted (16)")),
    }
    Ok(())
}

fn state_text(buffer: &mut [u8]) -> Result<&str> {
    if exists(STATE)? {
        text(read_file(STATE, buffer, false)?)
    } else {
        Ok(STATE_MAGIC)
    }
}

fn verify_receipt(receipt: Receipt<'_>, io: &mut [u8]) -> Result<()> {
    let path = app_path(receipt.name)?;
    verify_file(path.text(), receipt.size, &receipt.digest, io)?;
    if safe(path.text(), false, true)?.mode != 0o555 {
        return Err(Error::Policy("installed executable permissions changed"));
    }
    Ok(())
}

fn phase(label: &str) -> Result<()> {
    if TESTING && exists("/tmp/pkg-cut")? {
        let mut buffer = [0; 32];
        if text(read_file("/tmp/pkg-cut", &mut buffer, false)?)?.trim() == label {
            os::eprintln!("pkg: TEST phase {label}");
            loop {
                os::yield_now();
            }
        }
    }
    Ok(())
}

struct Workspace {
    before: &'static mut [u8],
    after: &'static mut [u8],
    journal: &'static mut [u8],
    io: &'static mut [u8],
}

impl Workspace {
    fn new() -> Result<Self> {
        Ok(Self {
            before: pages(MAX_STATE)?,
            after: pages(MAX_STATE)?,
            journal: pages(MAX_TRANSACTION)?,
            io: pages(IO_WORKSPACE)?,
        })
    }

    fn recover(&mut self) -> Result<bool> {
        if !exists(INTENT)? {
            return Ok(false);
        }
        require_v4()?;
        let transaction = Transaction::parse(text(read_file(INTENT, self.journal, false)?)?)?;
        let current = state_text(self.before)?;
        if current != transaction.before && current != transaction.after {
            return Err(Error::Policy(
                "transaction/state mismatch; offline inspection required",
            ));
        }
        let path = app_path(transaction.name)?;
        if let Some(new) = transaction.new {
            if current == transaction.before && exists(STAGE)? {
                verify_file(STAGE, new.size, &new.digest, self.io)?;
                if safe(STAGE, false, true)?.mode != 0o555 {
                    return Err(Error::Policy("staged executable permissions changed"));
                }
                // Refuse to replace an unexpected live inode, even during recovery.
                if exists(path.text())? {
                    let old = transaction
                        .old
                        .ok_or(Error::Policy("unowned live file during recovery"))?;
                    if old.installed {
                        verify_receipt(old, self.io)?;
                    } else {
                        safe(path.text(), false, true)?;
                    }
                } else if transaction.old.is_some_and(|r| r.installed) {
                    return Err(Error::Policy("installed file missing before activation"));
                }
                os::rename(STAGE, path.text())?;
            }
            verify_receipt(new, self.io)?;
        } else if exists(path.text())? {
            if current == transaction.after {
                return Err(Error::Policy("removed file unexpectedly reappeared"));
            }
            verify_receipt(
                transaction
                    .old
                    .ok_or(Error::Policy("missing removal receipt"))?,
                self.io,
            )?;
            os::unlink(path.text())?;
        }
        phase("activate")?;
        if current == transaction.before {
            replace_private(STATE_NEW, transaction.after.as_bytes(), false)?;
            if text(read_file(STATE_NEW, self.after, false)?)? != transaction.after {
                return Err(Error::Policy("receipt snapshot readback mismatch"));
            }
            os::control::chmod(STATE_NEW, 0o644)?;
            phase("state-staged")?;
            os::rename(STATE_NEW, STATE)?;
        }
        if state_text(self.before)? != transaction.after {
            return Err(Error::Policy("receipt commit readback mismatch"));
        }
        phase("state")?;
        discard(STAGE, true)?;
        discard(STATE_NEW, false)?;
        discard(CATALOG_NEW, false)?;
        os::unlink(INTENT)?;
        phase("clear")?;
        Ok(true)
    }

    fn commit(&mut self, name: &str, next: Option<Receipt<'_>>) -> Result<()> {
        no_transaction()?;
        let before = state_text(self.before)?;
        let mut desired = State::parse(before)?;
        let previous = desired.find(name);
        let path = app_path(name)?;
        if let Some(old) = previous {
            if old.installed {
                verify_receipt(old, self.io)?;
            } else if exists(path.text())? {
                safe(path.text(), false, true)?;
            }
        } else if exists(path.text())? {
            return Err(Error::Policy("refusing to overwrite an unowned file"));
        }
        change(&mut desired, name, next)?;
        let length = snapshot(&desired, self.after)?;
        let mut journal = Text {
            bytes: self.journal,
            length: 0,
        };
        write!(journal, "{TRANSACTION_MAGIC}{name}\n{before}\n")?;
        journal.write_str(text(&self.after[..length])?)?;
        Transaction::parse(text(&journal.bytes[..journal.length])?)?;
        if let Some(receipt) = next {
            verify_file(STAGE, receipt.size, &receipt.digest, self.io)?;
            if safe(STAGE, false, true)?.mode != 0o555 {
                return Err(Error::Policy("staged executable permissions changed"));
            }
        }
        phase("stage")?;
        replace_private(INTENT_NEW, &journal.bytes[..journal.length], false)?;
        let count = journal.length;
        // Reuse after only after the desired snapshot is copied to the journal.
        let readback = read_file(INTENT_NEW, self.io, false)?;
        if readback != &journal.bytes[..count] {
            return Err(Error::Policy("transaction readback mismatch"));
        }
        phase("intent-staged")?;
        os::rename(INTENT_NEW, INTENT)?;
        phase("intent")?;
        self.recover()?;
        Ok(())
    }
}

fn recover() -> Result<i32> {
    let lock = setup(true)?;
    require_v4()?;
    let mut work = Workspace::new()?;
    let recovered = work.recover()?;
    discard(STAGE, true)?;
    discard(INTENT_NEW, false)?;
    discard(STATE_NEW, false)?;
    discard(CATALOG_NEW, false)?;
    lock.close()?;
    os::println!(
        "pkg: {}",
        if recovered {
            "recovered package transaction"
        } else {
            "no pending package transaction"
        }
    );
    Ok(0)
}

fn install(name: Option<&str>, upgrade: bool) -> Result<i32> {
    let lock = setup(true)?;
    if !v4()? {
        if upgrade {
            require_v4()?;
        }
        lock.close()?;
        return legacy_install(name.ok_or(Error::Policy("usage: pkg install NAME"))?);
    }
    let mut work = Workspace::new()?;
    if work.recover()? {
        os::println!("pkg: recovered package transaction");
    }
    let cache = pages(MAX_CATALOG + 128)?;
    let tokens = tokens()?;
    let catalog = bundle(read_file(CATALOG, cache, false)?, tokens, true)?;
    let before = state_text(work.before)?;
    let mut projected = State::parse(before)?;
    let mut roots = [0; MAX_PACKAGES];
    let mut count = 0;
    if let Some(name) = name {
        if upgrade && !projected.find(name).is_some_and(|r| r.installed) {
            return Err(Error::Policy("upgrade target is not installed"));
        }
        roots[0] = catalog.find(name)?;
        count = 1;
    } else {
        for receipt in projected.receipts[..projected.count]
            .iter()
            .flatten()
            .filter(|r| r.installed)
        {
            roots[count] = catalog.find(receipt.name)?;
            count += 1;
        }
    }
    let plan = catalog.resolve(&roots[..count])?;
    for &index in &plan.indices[..plan.count] {
        let package = catalog.packages[index];
        let receipt = Receipt::from(package);
        if let Some(old) = projected.find(package.name) {
            if old != receipt
                && (Receipt {
                    installed: true,
                    ..old
                }) != receipt
            {
                if !upgrade || !old.installed {
                    return Err(Error::Policy(
                        "different installed/pending version; use pkg upgrade NAME",
                    ));
                }
                if minik_pkg::compare_versions(package.version, old.version)?
                    != core::cmp::Ordering::Greater
                {
                    return Err(Error::Policy(
                        "downgrade or same-version metadata replacement rejected",
                    ));
                }
            }
        }
        change(&mut projected, package.name, Some(receipt))?;
    }
    projected.check_dependencies()?;
    // Validate all installed payloads, including unchanged reverse dependents,
    // before the first graph mutation.
    let original = State::parse(before)?;
    for receipt in original.receipts[..original.count]
        .iter()
        .flatten()
        .filter(|r| r.installed)
    {
        verify_receipt(*receipt, work.io)?;
    }
    for &index in &plan.indices[..plan.count] {
        let package = catalog.packages[index];
        let state = load_state(work.before)?;
        let receipt = Receipt::from(package);
        if state.find(package.name) == Some(receipt) {
            verify_receipt(receipt, work.io)?;
            os::println!(
                "pkg: {} {} already installed",
                package.name,
                package.version
            );
            continue;
        }
        download_stage(
            url(package.path)?.text(),
            package.size,
            &package.digest,
            work.io,
        )?;
        work.commit(package.name, Some(receipt))?;
        os::println!(
            "pkg: installed {} {} ({} bytes)",
            package.name,
            package.version,
            package.size
        );
    }
    load_state(work.before)?.check_dependencies()?;
    lock.close()?;
    Ok(0)
}

fn remove(name: &str) -> Result<i32> {
    let lock = setup(true)?;
    require_v4()?;
    let mut work = Workspace::new()?;
    if work.recover()? {
        os::println!("pkg: recovered package transaction");
    }
    let mut state = load_state(work.before)?;
    let receipt = state
        .find(name)
        .ok_or(Error::Policy("package is not installed"))?;
    if !receipt.installed {
        return Err(Error::Policy(
            "pending legacy package; complete installation first",
        ));
    }
    if state.receipts[..state.count].iter().flatten().any(|r| {
        r.name != name
            && r.depends[..r.dependency_count]
                .iter()
                .any(|d| d.name == name)
    }) {
        return Err(Error::Policy("package is required by an installed package"));
    }
    change(&mut state, name, None)?;
    state.check_dependencies()?;
    work.commit(name, None)?;
    lock.close()?;
    os::println!("pkg: removed {name}");
    Ok(0)
}

fn search(query: &str) -> Result<i32> {
    let lock = setup(false)?;
    no_transaction()?;
    let cache = pages(MAX_CATALOG + 128)?;
    let tokens = tokens()?;
    let catalog = bundle(read_file(CATALOG, cache, false)?, tokens, true)?;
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

fn installed(name: Option<&str>, arguments: &str, incoming: Option<&os::ArgVector>) -> Result<i32> {
    let lock = setup(false)?;
    no_transaction()?;
    let state_buffer = pages(MAX_STATE)?;
    let state = load_state(state_buffer)?;
    state.check_dependencies()?;
    let io = pages(IO_WORKSPACE)?;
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
        verify_receipt(*receipt, io)?;
        if name.is_some() {
            selected = Some(*receipt);
        } else {
            os::println!("{} {} installed", receipt.name, receipt.version);
        }
    }
    if name.is_some() {
        let receipt = selected.ok_or(Error::Policy("package is not installed"))?;
        let path = app_path(receipt.name)?;
        let mut command = Buffer::<{ os::MAX_ARGS }>::default();
        write!(command, "{}{arguments}", path.text())?;
        let mut vector = os::ArgVector::EMPTY;
        vector.push(path.text(), os::MAX_ARGC)?;
        for argument in incoming
            .ok_or(Error::Policy("missing structured package arguments"))?
            .iter()
            .skip(3)
        {
            vector.push(argument, os::MAX_ARGC)?;
        }
        // Hold the cooperative lock through spawn, not through the app lifetime.
        let pid =
            os::arguments::spawn_vector(path.text(), command.text(), &vector, Some([0, 1, 2]))?;
        lock.close()?;
        return Ok(os::wait(pid)?);
    }
    lock.close()?;
    Ok(0)
}

const LEFTOVERS: [(&str, bool, usize); 4] = [
    (STAGE, true, MAX_ARTIFACT),
    (INTENT_NEW, false, MAX_TRANSACTION),
    (STATE_NEW, false, MAX_STATE),
    (CATALOG_NEW, false, MAX_CATALOG + 128),
];

fn health(name: Option<&str>, doctor: bool) -> Result<i32> {
    let lock = setup(false)?;
    no_transaction()?;
    if !exists(STATE)? {
        return Err(Error::Policy(
            "installed state missing; package health unknown",
        ));
    }
    let state_buffer = pages(MAX_STATE)?;
    let state = load_state(state_buffer)?;
    let io = pages(IO_WORKSPACE)?;
    let mut failed = false;
    let mut count = 0;
    os::println!("pkg: offline receipt verification; catalog not consulted");
    if let Err(error) = state.check_dependencies() {
        os::eprintln!("pkg: installed dependencies: {}", Error::from(error));
        failed = true;
    }
    for receipt in state.receipts[..state.count].iter().flatten() {
        if name.is_some_and(|name| name != receipt.name) {
            continue;
        }
        count += 1;
        if !receipt.installed {
            os::eprintln!(
                "pkg: {} {} pending; health unknown, retry pkg install NAME",
                receipt.name,
                receipt.version
            );
            failed = true;
        } else {
            match verify_receipt(*receipt, io) {
                Ok(()) => os::println!("pkg: {} {} verified", receipt.name, receipt.version),
                Err(error) => {
                    os::eprintln!("pkg: {} {}: {error}", receipt.name, receipt.version);
                    failed = true;
                }
            }
        }
        if doctor && receipt.installed {
            if receipt.dependency_count == 0 {
                os::println!("pkg: {}: no recorded dependencies", receipt.name);
            }
            for dependency in &receipt.depends[..receipt.dependency_count] {
                match state.find(dependency.name) {
                    Some(actual) => os::println!(
                        "pkg: {} requires {}@{}; recorded {} ({})",
                        receipt.name,
                        dependency.name,
                        dependency.version,
                        actual.version,
                        if actual.installed {
                            "installed"
                        } else {
                            "pending"
                        }
                    ),
                    None => os::println!(
                        "pkg: {} requires {}@{}; missing",
                        receipt.name,
                        dependency.name,
                        dependency.version
                    ),
                }
            }
        }
    }
    if name.is_some() && count == 0 {
        return Err(Error::Policy("package is not installed"));
    }
    if doctor {
        os::println!("pkg: cache layout: one catalog file (not checked), no retained downloads");
        for (path, executable, bound) in LEFTOVERS {
            if exists(path)? {
                let stat = safe(path, false, executable)?;
                os::println!(
                    "pkg: leftover {path} ({} bytes); pkg clean as uid 0",
                    stat.size
                );
                if stat.size > bound as u64 {
                    return Err(Error::Policy(
                        "cleanup artifact exceeds package bound; offline inspection required",
                    ));
                }
            }
        }
    }
    lock.close()?;
    os::println!("pkg: checked {count} receipts");
    Ok(i32::from(failed))
}

fn clean() -> Result<i32> {
    let lock = setup(true)?;
    no_transaction()?;
    require_v4()?;
    if !exists(STATE)? {
        return Err(Error::Policy(
            "installed state missing; package health unknown",
        ));
    }
    let state_buffer = pages(MAX_STATE)?;
    let state = load_state(state_buffer)?;
    state.check_dependencies()?;
    let io = pages(IO_WORKSPACE)?;
    for receipt in state.receipts[..state.count].iter().flatten() {
        if !receipt.installed {
            return Err(Error::Policy(
                "pending legacy package; complete installation before cleanup",
            ));
        }
        verify_receipt(*receipt, io)?;
    }
    // Preflight every known path before unlinking any; never scan arbitrary names.
    let mut present = [false; LEFTOVERS.len()];
    let mut bytes = 0;
    for (index, (path, executable, bound)) in LEFTOVERS.iter().enumerate() {
        if exists(path)? {
            let stat = safe(path, false, *executable)?;
            if stat.size > *bound as u64 {
                return Err(Error::Policy(
                    "cleanup artifact exceeds package bound; offline inspection required",
                ));
            }
            present[index] = true;
            bytes += stat.size;
        }
    }
    let mut count = 0;
    for (index, (path, executable, _)) in LEFTOVERS.iter().enumerate() {
        if present[index] {
            discard(path, *executable)?;
            count += 1;
            os::println!("pkg: removed leftover {path}");
        }
    }
    lock.close()?;
    os::println!("pkg: cleaned {count} temporary files ({bytes} bytes); retained catalog, receipts and packages");
    Ok(0)
}

fn execute() -> Result<i32> {
    if TESTING {
        os::eprintln!("pkg: TEST REPOSITORY/TRUST (not for production)");
    }
    let mut buffer = [0; os::MAX_ARGS];
    let args = os::args(&mut buffer)?;
    let incoming = os::arguments::argv()?;
    if incoming.iter().nth(1) == Some("run") {
        let name = incoming
            .iter()
            .nth(2)
            .filter(|name| minik_pkg::valid_name(name))
            .ok_or(Error::Policy("usage: pkg run NAME [ARGS]"))?;
        // Package names contain no whitespace. Preserve the original raw suffix
        // for legacy GET_ARGS consumers, independently of the decoded argv.
        let raw_name = args
            .split_whitespace()
            .nth(2)
            .ok_or(Error::Policy("missing raw package command"))?;
        let start = raw_name.as_ptr() as usize - args.as_ptr() as usize + raw_name.len();
        return installed(Some(name), &args[start..], Some(&incoming));
    }
    let mut parts = args.split_whitespace();
    parts.next();
    let command = parts.next();
    match command {
        Some("update") if parts.next().is_none() => update(),
        Some("list") if parts.next().is_none() => installed(None, "", None),
        Some("doctor") if parts.next().is_none() => health(None, true),
        Some("clean") if parts.next().is_none() => clean(),
        Some("verify") => {
            let name = parts.next();
            if name.is_some_and(|n| !minik_pkg::valid_name(n)) || parts.next().is_some() {
                return Err(Error::Policy("usage: pkg verify [NAME]"));
            }
            health(name, false)
        }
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
            install(Some(name), false)
        }
        Some("upgrade") => {
            let name = parts.next();
            if name.is_some_and(|n| !minik_pkg::valid_name(n)) || parts.next().is_some() {
                return Err(Error::Policy("usage: pkg upgrade [NAME]"));
            }
            install(name, true)
        }
        Some("remove") => {
            let name = parts.next().filter(|n| minik_pkg::valid_name(n))
                .ok_or(Error::Policy("usage: pkg remove NAME"))?;
            if parts.next().is_some() {
                return Err(Error::Policy("usage: pkg remove NAME"));
            }
            remove(name)
        }
        Some("recover") if parts.next().is_none() => recover(),
        _ => Err(Error::Policy(
            "usage: pkg update | search [QUERY] | install NAME | upgrade [NAME] | remove NAME | recover | list | verify [NAME] | doctor | clean | run NAME [ARGS]",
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
