use crate::{http::Error, raw_syscall, SocketIo, MONOTONIC_MS, RANDOM_BYTES, UNIX_TIME};
use core::ffi::{c_char, c_int};
use core::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};

extern "C" {
    fn minik_tls_open(
        handle: u64,
        hostname: *const c_char,
        flags: *mut u32,
        arena: *mut u8,
    ) -> c_int;
    fn minik_tls_open_with_ca(
        handle: u64,
        hostname: *const c_char,
        flags: *mut u32,
        arena: *mut u8,
        ca: *const u8,
        ca_length: usize,
    ) -> c_int;
    fn minik_tls_read(data: *mut u8, length: usize) -> c_int;
    fn minik_tls_write(data: *const u8, length: usize) -> c_int;
    fn minik_tls_next_request(data: *const u8, length: usize) -> c_int;
    fn minik_tls_close() -> c_int;
    fn minik_tls_free();
    fn minik_tls_test_trust() -> c_int;
    fn minik_crypto_sha256(data: *const u8, length: usize, output: *mut u8) -> c_int;
    fn minik_crypto_sha256_start(context: *mut u64) -> c_int;
    fn minik_crypto_sha256_update(context: *mut u64, data: *const u8, length: usize) -> c_int;
    fn minik_crypto_sha256_finish(context: *mut u64, output: *mut u8) -> c_int;
    fn minik_crypto_sha256_free(context: *mut u64);
    fn minik_crypto_verify(
        key: *const u8,
        key_length: usize,
        digest: *const u8,
        signature: *const u8,
        signature_length: usize,
        arena: *mut u8,
    ) -> c_int;
}

static IO_ERROR: AtomicI64 = AtomicI64::new(0);
static OWNED: AtomicBool = AtomicBool::new(false);
static WORKSPACE: AtomicU64 = AtomicU64::new(0);

const ARENA_PAGES: usize = 128;
const RUNTIME_RESERVE: usize = 16;

struct Arena(u64, bool);

/// Opt in to one process-lifetime TLS workspace before admitting large caches.
/// The existing exclusive session lease still serializes every use.
pub fn preallocate_workspace() -> Result<(), Error> {
    let _lease = Lease::acquire()?;
    if WORKSPACE.load(Ordering::Acquire) == 0 {
        let arena = Arena::new(0)?;
        // Charge all pages now, so later cache admission includes the workspace.
        unsafe { core::ptr::write_bytes(arena.0 as *mut u8, 0, ARENA_PAGES * crate::PAGE_SIZE) };
        WORKSPACE.store(arena.0, Ordering::Release);
        core::mem::forget(arena);
    }
    Ok(())
}

pub fn with_idle_workspace<R>(length: usize, operation: impl FnOnce(&mut [u8]) -> R)
    -> Result<Option<R>, Error>
{
    if length > ARENA_PAGES * crate::PAGE_SIZE {
        return Ok(None);
    }
    let _lease = Lease::acquire()?;
    let address = WORKSPACE.load(Ordering::Acquire);
    if address == 0 {
        return Ok(None);
    }
    let arena = Arena(address, false);
    // The lease excludes both live TLS sessions and another scratch borrower.
    let bytes = unsafe { core::slice::from_raw_parts_mut(arena.0 as *mut u8, length) };
    Ok(Some(operation(bytes)))
}

impl Arena {
    fn new(additional_bytes: usize) -> Result<Self, Error> {
        let workspace = WORKSPACE.load(Ordering::Acquire);
        let required = (if workspace == 0 { ARENA_PAGES } else { 0 })
            .checked_add(additional_bytes.div_ceil(crate::PAGE_SIZE))
            .and_then(|n| n.checked_add(RUNTIME_RESERVE))
            .ok_or(Error::TlsPlatform("arena reserve overflow", crate::INVALID))?;
        let pid = unsafe { raw_syscall(crate::SELF_PID, 0, 0, 0, 0) };
        if pid <= 0 {
            return Err(Error::TlsPlatform("arena process identity", pid));
        }
        let mut owned = None;
        for index in 0..16 {
            let info = crate::runtime::process_info(index)
                .map_err(|error| Error::TlsPlatform("arena memory accounting", error))?;
            if let Some(info) = info {
                if info.pid == pid as u64 {
                    owned = Some(info.owned_frames);
                    break;
                }
            }
        }
        let owned = owned.ok_or(Error::TlsPlatform(
            "arena process accounting",
            crate::NOT_FOUND,
        ))?;
        if (crate::memory::current_limit() as u64).saturating_sub(owned) < required as u64 {
            return Err(Error::TlsPlatform("arena page budget", crate::NO_MEMORY));
        }
        let mut group = crate::control::group_info(0)
            .map_err(|error| Error::TlsPlatform("arena group accounting", error))?;
        for _ in 0..16 {
            if group.limits.pages != 0
                && group.limits.pages.saturating_sub(group.pages) < required as u64
            {
                return Err(Error::TlsPlatform("arena group page quota", crate::QUOTA));
            }
            if group.parent == 0 {
                if workspace != 0 {
                    return Ok(Self(workspace, false));
                }
                return crate::memory::reserve(ARENA_PAGES, crate::VM_READ | crate::VM_WRITE)
                    .map(|address| Self(address, true))
                    .map_err(|error| Error::TlsPlatform("arena mapping", error));
            }
            group = crate::control::group_info(group.parent)
                .map_err(|error| Error::TlsPlatform("arena ancestor accounting", error))?;
        }
        Err(Error::TlsPlatform("arena group ancestry", crate::INVALID))
    }
    fn pointer(&self) -> *mut u8 {
        self.0 as *mut u8
    }
}

impl Drop for Arena {
    fn drop(&mut self) {
        if !self.1 {
            // Do not retain a prior connection's secrets in the reusable arena.
            for index in 0..ARENA_PAGES * crate::PAGE_SIZE / 8 {
                unsafe { core::ptr::write_volatile((self.0 as *mut u64).add(index), 0) };
            }
            return;
        }
        if let Err(error) = crate::memory::unmap(self.0, ARENA_PAGES) {
            crate::eprintln!("TLS arena unmap failed: {}", error);
        }
    }
}

pub fn sha256(data: &[u8]) -> Result<[u8; 32], Error> {
    let mut digest = [0; 32];
    let code = unsafe { minik_crypto_sha256(data.as_ptr(), data.len(), digest.as_mut_ptr()) };
    if code != 0 {
        return Err(Error::Tls(code, 0));
    }
    Ok(digest)
}

pub struct Sha256 {
    context: [u64; 16],
}

impl Sha256 {
    pub fn new() -> Result<Self, Error> {
        let mut hash = Self { context: [0; 16] };
        let code = unsafe { minik_crypto_sha256_start(hash.context.as_mut_ptr()) };
        if code != 0 {
            return Err(Error::Tls(code, 0));
        }
        Ok(hash)
    }

    pub fn update(&mut self, bytes: &[u8]) -> Result<(), Error> {
        let code = unsafe {
            minik_crypto_sha256_update(self.context.as_mut_ptr(), bytes.as_ptr(), bytes.len())
        };
        if code != 0 {
            return Err(Error::Tls(code, 0));
        }
        Ok(())
    }

    pub fn finish(mut self) -> Result<[u8; 32], Error> {
        let mut digest = [0; 32];
        let code =
            unsafe { minik_crypto_sha256_finish(self.context.as_mut_ptr(), digest.as_mut_ptr()) };
        if code != 0 {
            return Err(Error::Tls(code, 0));
        }
        Ok(digest)
    }
}

impl Drop for Sha256 {
    fn drop(&mut self) {
        unsafe { minik_crypto_sha256_free(self.context.as_mut_ptr()) };
    }
}

pub fn verify_p256(key: &[u8], data: &[u8], signature: &[u8]) -> Result<(), Error> {
    let _lease = Lease::acquire()?;
    let digest = sha256(data)?;
    let arena = Arena::new(0)?;
    let code = unsafe {
        minik_crypto_verify(
            key.as_ptr(),
            key.len(),
            digest.as_ptr(),
            signature.as_ptr(),
            signature.len(),
            arena.pointer(),
        )
    };
    if code != 0 {
        return Err(Error::Tls(code, 0));
    }
    Ok(())
}

struct Lease;

impl Lease {
    fn acquire() -> Result<Self, Error> {
        OWNED
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .map(|_| Self)
            .map_err(|_| Error::TlsPlatform("session ownership", crate::BUSY))
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        OWNED.store(false, Ordering::Release);
    }
}

pub struct Tls {
    _arena: Arena,
    _lease: Lease,
}

impl Tls {
    pub fn open(handle: u64, hostname: &str, additional_bytes: usize) -> Result<Self, Error> {
        Self::open_session(handle, hostname, additional_bytes, None)
    }

    /// Explicit per-connection DER CA, copied into the leased TLS arena.
    /// Does not consult, append to, or mutate the process's compiled root bundle.
    /// Hostname, validity, chain and signature verification remain mandatory.
    pub fn open_with_ca(handle: u64, hostname: &str, additional_bytes: usize, ca: &[u8])
        -> Result<Self, Error>
    {
        if ca.is_empty() || ca.len() > 8192 || hostname.is_empty() || hostname.len() > 253
            || hostname.split('.').any(|label| label.is_empty() || label.len() > 63
                || label.starts_with('-') || label.ends_with('-')
                || !label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
        {
            return Err(Error::TlsPlatform("scoped CA or hostname input", crate::INVALID));
        }
        Self::open_session(handle, hostname, additional_bytes, Some(ca))
    }

    fn open_session(handle: u64, hostname: &str, additional_bytes: usize, ca: Option<&[u8]>)
        -> Result<Self, Error>
    {
        let lease = Lease::acquire()?;
        let time = unsafe { raw_syscall(UNIX_TIME, 0, 0, 0, 0) };
        if time < 0 {
            return Err(Error::TlsPlatform("UTC clock", time));
        }
        let mut name = [0u8; 254];
        name[..hostname.len()].copy_from_slice(hostname.as_bytes());
        let arena = Arena::new(additional_bytes)?;
        let mut flags = 0;
        if ca.is_none() && unsafe { minik_tls_test_trust() } != 0 {
            crate::println!("TLS: TEST TRUST BUNDLE (not for production)");
        }
        IO_ERROR.store(0, Ordering::Relaxed);
        let result = unsafe {
            match ca {
                None => minik_tls_open(handle, name.as_ptr().cast(), &mut flags, arena.pointer()),
                Some(ca) => minik_tls_open_with_ca(handle, name.as_ptr().cast(), &mut flags,
                    arena.pointer(), ca.as_ptr(), ca.len()),
            }
        };
        let session = Self {
            _lease: lease,
            _arena: arena,
        };
        if result != 0 {
            return Err(session.error(result, flags));
        }
        Ok(session)
    }

    fn error(&self, code: i32, flags: u32) -> Error {
        let io = IO_ERROR.load(Ordering::Relaxed);
        if io != 0 {
            Error::TlsPlatform("entropy or socket I/O", io)
        } else {
            Error::Tls(code, flags)
        }
    }

    pub fn read(&mut self, data: &mut [u8]) -> Result<usize, Error> {
        let result = unsafe { minik_tls_read(data.as_mut_ptr(), data.len()) };
        if result < 0 {
            Err(self.error(result, 0))
        } else {
            Ok(result as usize)
        }
    }

    pub fn send_all(&mut self, mut data: &[u8]) -> Result<(), Error> {
        while !data.is_empty() {
            let result = unsafe { minik_tls_write(data.as_ptr(), data.len()) };
            if result <= 0 {
                return Err(self.error(result, 0));
            }
            data = &data[result as usize..];
        }
        Ok(())
    }

    /// Only HTTP's fully consumed idle connection may start another transaction.
    /// Renew the bridge budget after the entire new header is sent, never on a
    /// partial write; the caller's navigation deadline is independent.
    pub fn send_next_request_head(&mut self, data: &[u8]) -> Result<(), Error> {
        let result = unsafe { minik_tls_next_request(data.as_ptr(), data.len()) };
        if result != 0 {
            return Err(self.error(result, 0));
        }
        Ok(())
    }

    pub fn close(&mut self) -> Result<(), Error> {
        let result = unsafe { minik_tls_close() };
        if result != 0 {
            Err(self.error(result, 0))
        } else {
            Ok(())
        }
    }
}

impl Drop for Tls {
    fn drop(&mut self) {
        unsafe { minik_tls_free() };
    }
}

#[no_mangle]
extern "C" fn minik_time(output: *mut i64) -> i64 {
    let result = unsafe { raw_syscall(UNIX_TIME, 0, 0, 0, 0) };
    if !output.is_null() {
        unsafe { *output = result };
    }
    result
}

#[no_mangle]
extern "C" fn minik_tls_millis() -> i64 {
    unsafe { raw_syscall(MONOTONIC_MS, 0, 0, 0, 0) }
}

#[no_mangle]
extern "C" fn minik_tls_entropy(data: *mut u8, length: usize) -> c_int {
    for offset in (0..length).step_by(256) {
        let count = (length - offset).min(256);
        let result =
            unsafe { raw_syscall(RANDOM_BYTES, data.add(offset) as u64, count as u64, 0, 0) };
        if result < 0 {
            IO_ERROR.store(result, Ordering::Relaxed);
            return -0x34;
        }
    }
    0
}

fn socket_io(handle: u64, pointer: u64, length: usize, operation: u64) -> i64 {
    let mut request = SocketIo {
        buffer: pointer,
        length: length.min(crate::SOCKET_BUFFER) as u64,
        timeout_ms: 3000,
        ..SocketIo::default()
    };
    let result = crate::request::socket_io(operation, handle, &mut request);
    if result < 0 {
        IO_ERROR.store(result, Ordering::Relaxed);
    }
    result
}

#[no_mangle]
extern "C" fn minik_tls_send(handle: u64, data: *const u8, length: usize) -> i64 {
    socket_io(handle, data as u64, length, crate::SOCKET_SEND)
}

#[no_mangle]
extern "C" fn minik_tls_recv(handle: u64, data: *mut u8, length: usize) -> i64 {
    socket_io(handle, data as u64, length, crate::SOCKET_RECV)
}

#[no_mangle]
extern "C" fn minik_tls_abort(_code: c_int) -> ! {
    crate::println!("TLS: allocator invariant failure");
    crate::exit(1)
}
