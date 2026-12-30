//! Native SSH exec, backed by pinned upstream libssh2 and Mbed TLS.
//! A trusted SHA-256 host-key pin is mandatory; no TOFU or insecure fallback.
use crate::{memory, Socket, SocketAddress, SocketIo};
use core::ffi::{c_char, c_int};
use core::sync::atomic::{AtomicBool, Ordering};

const ARENA_PAGES: usize = 192;
static OWNED: AtomicBool = AtomicBool::new(false);

extern "C" {
    fn minik_ssh_open(handle: u64, arena: *mut u8, length: usize, pin: *const u8) -> c_int;
    fn minik_ssh_exec(
        user: *const c_char,
        user_length: usize,
        password: *const c_char,
        password_length: usize,
        command: *const c_char,
        command_length: usize,
    ) -> c_int;
    fn minik_ssh_destroy();
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Platform(i64),
    Protocol(i32),
    HostKey,
    Timeout,
    OutputLimit,
    Invalid,
    Busy,
}

impl core::fmt::Display for Error {
    fn fmt(&self, out: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Platform(code) => write!(out, "{} ({})", crate::error_message(*code), code),
            Self::Protocol(code) => write!(out, "SSH protocol/authentication error ({})", code),
            Self::HostKey => out.write_str("host key does not match the trusted SHA-256 pin"),
            Self::Timeout => out.write_str("30-second SSH session deadline exceeded"),
            Self::OutputLimit => out.write_str("256-KiB SSH output limit exceeded"),
            Self::Invalid => out.write_str("invalid SSH argument"),
            Self::Busy => out.write_str("another SSH session is active in this process"),
        }
    }
}

fn checked(code: i32) -> Result<i32, Error> {
    match code {
        -1001 => Err(Error::HostKey),
        -1002 => Err(Error::Timeout),
        -1003 => Err(Error::OutputLimit),
        -1004 => Err(Error::Platform(crate::UNAVAILABLE)),
        code if code < 0 => Err(Error::Protocol(code)),
        code => Ok(code),
    }
}

struct Workspace(u64);
impl Drop for Workspace {
    fn drop(&mut self) {
        unsafe {
            minik_ssh_destroy();
            for offset in 0..ARENA_PAGES * crate::PAGE_SIZE {
                core::ptr::write_volatile((self.0 as *mut u8).add(offset), 0);
            }
        }
        if let Err(error) = memory::unmap(self.0, ARENA_PAGES) {
            crate::eprintln!(
                "ssh: workspace cleanup failed: {} ({})",
                crate::error_message(error),
                error
            );
        }
    }
}
struct Lease;
impl Drop for Lease {
    fn drop(&mut self) {
        OWNED.store(false, Ordering::Release);
    }
}

/// Execute one remote command with immediate stdin EOF. Returns the remote
/// exit status; stdout/stderr are streamed to the corresponding local fd.
/// Console control bytes are escaped; redirected output remains binary.
pub fn exec(
    peer: SocketAddress,
    pin: &[u8; 32],
    user: &str,
    password: &[u8],
    command: &str,
) -> Result<i32, Error> {
    if user.is_empty()
        || user.len() > 128
        || user.as_bytes().contains(&0)
        || password.is_empty()
        || password.len() > 256
        || command.is_empty()
        || command.len() > 1024
        || command.as_bytes().contains(&0)
    {
        return Err(Error::Invalid);
    }
    OWNED
        .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .map_err(|_| Error::Busy)?;
    let _lease = Lease;
    let socket = Socket::new(crate::TCP).map_err(Error::Platform)?;
    memory::admit(ARENA_PAGES + 16).map_err(Error::Platform)?;
    let address =
        memory::reserve(ARENA_PAGES, crate::VM_READ | crate::VM_WRITE).map_err(Error::Platform)?;
    let _workspace = Workspace(address);
    socket.connect(peer, 5000).map_err(Error::Platform)?;
    checked(unsafe {
        minik_ssh_open(
            socket.handle(),
            address as *mut u8,
            ARENA_PAGES * crate::PAGE_SIZE,
            pin.as_ptr(),
        )
    })?;
    let mut terminated = [0u8; 1025];
    terminated[..command.len()].copy_from_slice(command.as_bytes());
    checked(unsafe {
        minik_ssh_exec(
            user.as_ptr().cast(),
            user.len(),
            password.as_ptr().cast(),
            password.len(),
            terminated.as_ptr().cast(),
            command.len(),
        )
    })
}

/// Decode the SHA-256 digest of the SSH wire-format public host key.
pub fn parse_pin(text: &str) -> Result<[u8; 32], Error> {
    if text.len() != 64 {
        return Err(Error::Invalid);
    }
    let mut pin = [0; 32];
    for (out, pair) in pin.iter_mut().zip(text.as_bytes().chunks_exact(2)) {
        fn hex(byte: u8) -> Result<u8, Error> {
            match byte {
                b'0'..=b'9' => Ok(byte - b'0'),
                b'a'..=b'f' => Ok(byte - b'a' + 10),
                b'A'..=b'F' => Ok(byte - b'A' + 10),
                _ => Err(Error::Invalid),
            }
        }
        *out = hex(pair[0])? * 16 + hex(pair[1])?;
    }
    Ok(pin)
}

#[no_mangle]
extern "C" fn minik_ssh_millis() -> i64 {
    unsafe { crate::raw_syscall(crate::MONOTONIC_MS, 0, 0, 0, 0) }
}
#[no_mangle]
extern "C" fn minik_ssh_yield() {
    crate::yield_now();
}
#[no_mangle]
extern "C" fn minik_ssh_platform_abort() {
    crate::eprintln!("ssh: upstream library aborted");
    crate::exit(255);
}
#[no_mangle]
extern "C" fn minik_ssh_entropy(data: *mut u8, length: usize) -> c_int {
    for offset in (0..length).step_by(256) {
        let count = (length - offset).min(256);
        let code = unsafe {
            crate::raw_syscall(
                crate::RANDOM_BYTES,
                data.add(offset) as u64,
                count as u64,
                0,
                0,
            )
        };
        if code < 0 {
            return -1;
        }
    }
    0
}
#[no_mangle]
extern "C" fn minik_ssh_io(handle: u64, data: *mut u8, length: usize, send: c_int) -> i64 {
    let mut request = SocketIo {
        buffer: data as u64,
        length: length.min(crate::SOCKET_BUFFER) as u64,
        // Minik TCP send(0) deliberately never transmits. Its bounded send
        // waits for ACKs; receive remains a cooperative nonblocking poll.
        timeout_ms: if send != 0 { 1000 } else { 0 },
        ..SocketIo::default()
    };
    let operation = if send != 0 {
        crate::SOCKET_SEND
    } else {
        crate::SOCKET_RECV
    };
    match crate::request::socket_io(operation, handle, &mut request) {
        crate::WOULD_BLOCK => -11, // libssh2's transport ABI: -EAGAIN.
        code if code < 0 => -5,    // -EIO; never confuse Minik errno values with POSIX.
        code => code,
    }
}
#[no_mangle]
extern "C" fn minik_ssh_output(stream: c_int, data: *const u8, length: usize) -> c_int {
    let fd = if stream == 0 { 1 } else { 2 };
    let bytes = unsafe { core::slice::from_raw_parts(data, length) };
    let console = match crate::is_console(fd) {
        Ok(console) => console,
        Err(_) => return -1,
    };
    let result = if console {
        // Never allow an untrusted server to inject terminal escape sequences.
        let mut escaped = [0; 8192];
        let mut used = 0;
        if bytes.len() > 2048 {
            return -1;
        }
        for &byte in bytes {
            if byte == b'\n' || byte == b'\r' || byte == b'\t' || (0x20..=0x7e).contains(&byte) {
                escaped[used] = byte;
                used += 1;
            } else {
                escaped[used..used + 4].copy_from_slice(&[
                    b'\\',
                    b'x',
                    b"0123456789abcdef"[(byte >> 4) as usize],
                    b"0123456789abcdef"[(byte & 15) as usize],
                ]);
                used += 4;
            }
        }
        crate::write_all(fd, &escaped[..used])
    } else {
        crate::write_all(fd, bytes)
    };
    if result.is_ok() {
        0
    } else {
        -1
    }
}
