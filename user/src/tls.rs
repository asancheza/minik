use crate::{http::Error, raw_syscall, SocketIo, MONOTONIC_MS, RANDOM_BYTES, UNIX_TIME};
use core::ffi::{c_char, c_int};
use core::sync::atomic::{AtomicBool, AtomicI64, Ordering};

extern "C" {
    fn minik_tls_open(handle: u64, hostname: *const c_char, flags: *mut u32) -> c_int;
    fn minik_tls_read(data: *mut u8, length: usize) -> c_int;
    fn minik_tls_write(data: *const u8, length: usize) -> c_int;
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
    ) -> c_int;
}

static IO_ERROR: AtomicI64 = AtomicI64::new(0);
static OWNED: AtomicBool = AtomicBool::new(false);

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
    let code = unsafe {
        minik_crypto_verify(
            key.as_ptr(),
            key.len(),
            digest.as_ptr(),
            signature.as_ptr(),
            signature.len(),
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
    _lease: Lease,
}

impl Tls {
    pub fn open(handle: u64, hostname: &str) -> Result<Self, Error> {
        let lease = Lease::acquire()?;
        let time = unsafe { raw_syscall(UNIX_TIME, 0, 0, 0, 0) };
        if time < 0 {
            return Err(Error::TlsPlatform("UTC clock", time));
        }
        let mut name = [0u8; 254];
        name[..hostname.len()].copy_from_slice(hostname.as_bytes());
        let mut flags = 0;
        if unsafe { minik_tls_test_trust() } != 0 {
            crate::println!("TLS: TEST TRUST BUNDLE (not for production)");
        }
        IO_ERROR.store(0, Ordering::Relaxed);
        let result = unsafe { minik_tls_open(handle, name.as_ptr().cast(), &mut flags) };
        let session = Self { _lease: lease };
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
    let result = unsafe {
        raw_syscall(
            operation,
            handle,
            &mut request as *mut SocketIo as u64,
            0,
            0,
        )
    };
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
