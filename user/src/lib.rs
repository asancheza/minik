#![no_std]

use core::{
    arch::asm,
    fmt::{self, Write},
    str,
};
pub use minik_abi::*;
pub mod arguments;
pub mod audio;
pub use arguments::{
    argv, env_set, env_unset, environment, spawn_linux, spawn_profile_vector, spawn_vector,
};
pub use arguments::{env_set_extended, env_unset_extended, environment_extended};
pub mod buffer;
pub mod control;
pub mod display;
pub mod dns;
pub mod filetools;
pub mod games;
pub mod gameterminal;
pub mod graphical_console;
pub mod graphics;
pub mod html;
pub mod http;
pub mod memory;
pub mod netconfig;
pub mod pty;
pub mod request;
pub mod runtime;
pub mod shell;
pub mod shellinput;
pub mod ssh;
pub mod stream;
pub mod terminal;
pub mod text;
pub mod thread;
mod tls;
pub mod usb;
pub use tls::Tls;
pub mod crypto {
    pub use crate::tls::{sha256, verify_p256, Sha256};
}

pub type Result<T> = core::result::Result<T, i64>;

/// # Safety
/// Pointer arguments must obey the Minik ABI for the selected operation.
pub unsafe fn raw_syscall(number: u64, a: u64, b: u64, c: u64, d: u64) -> i64 {
    let result: i64;
    asm!("int 0x80", inlateout("rax") number => result,
        in("rdi") a, in("rsi") b, in("rdx") c, in("r10") d);
    result
}

fn result(value: i64) -> Result<usize> {
    if value < 0 {
        Err(value)
    } else {
        Ok(value as usize)
    }
}

pub fn write(bytes: &[u8]) -> Result<usize> {
    write_all(1, bytes)?;
    Ok(bytes.len())
}

pub fn open(path: &str, flags: u64) -> Result<u64> {
    result(unsafe { raw_syscall(FD_OPEN, path.as_ptr() as u64, path.len() as u64, flags, 0) })
        .map(|fd| fd as u64)
}

pub fn open_mode(path: &str, flags: u64, mode: u64) -> Result<u64> {
    result(unsafe {
        raw_syscall(
            FD_OPEN,
            path.as_ptr() as u64,
            path.len() as u64,
            flags | OPEN_MODE,
            mode,
        )
    })
    .map(|fd| fd as u64)
}

pub fn open_null(flags: u64) -> Result<u64> {
    result(unsafe { raw_syscall(FD_NULL, flags, 0, 0, 0) }).map(|fd| fd as u64)
}

pub fn chmod_fd(fd: u64, mode: u64) -> Result<()> {
    result(unsafe { raw_syscall(FD_CHMOD, fd, mode, 0, 0) }).map(|_| ())
}

pub fn file_limit(path: &str) -> Result<usize> {
    result(unsafe { raw_syscall(FILE_LIMIT, path.as_ptr() as u64, path.len() as u64, 0, 0) })
}

pub fn unlink(path: &str) -> Result<()> {
    result(unsafe { raw_syscall(UNLINK, path.as_ptr() as u64, path.len() as u64, 0, 0) })
        .map(|_| ())
}

pub fn rename(old: &str, new: &str) -> Result<()> {
    result(unsafe {
        raw_syscall(
            RENAME,
            old.as_ptr() as u64,
            old.len() as u64,
            new.as_ptr() as u64,
            new.len() as u64,
        )
    })
    .map(|_| ())
}

pub fn rename_no_replace(old: &str, new: &str) -> Result<()> {
    result(unsafe {
        raw_syscall(
            RENAME_NO_REPLACE,
            old.as_ptr() as u64,
            old.len() as u64,
            new.as_ptr() as u64,
            new.len() as u64,
        )
    })
    .map(|_| ())
}

pub fn chdir(path: &str) -> Result<()> {
    result(unsafe { raw_syscall(CHDIR, path.as_ptr() as u64, path.len() as u64, 0, 0) }).map(|_| ())
}

pub fn jail_enter(root: &str, uid: u32, gid: u32) -> Result<()> {
    result(unsafe {
        raw_syscall(
            JAIL_ENTER,
            root.as_ptr() as u64,
            root.len() as u64,
            uid as u64,
            gid as u64,
        )
    })
    .map(|_| ())
}

pub fn jail_info() -> Result<JailInfo> {
    let mut info = JailInfo::default();
    result(unsafe { raw_syscall(JAIL_INFO, &mut info as *mut _ as u64, 0, 0, 0) })?;
    Ok(info)
}

pub fn getcwd(buffer: &mut [u8]) -> Result<&str> {
    let len = result(unsafe {
        raw_syscall(
            GETCWD,
            buffer.as_mut_ptr() as u64,
            buffer.len() as u64,
            0,
            0,
        )
    })?;
    str::from_utf8(&buffer[..len]).map_err(|_| INVALID)
}

pub fn read(fd: u64, bytes: &mut [u8]) -> Result<usize> {
    result(unsafe {
        raw_syscall(
            FD_READ,
            fd,
            bytes.as_mut_ptr() as u64,
            bytes.len() as u64,
            0,
        )
    })
}

pub fn write_fd(fd: u64, bytes: &[u8]) -> Result<usize> {
    result(unsafe { raw_syscall(FD_WRITE, fd, bytes.as_ptr() as u64, bytes.len() as u64, 0) })
}

pub fn write_all(fd: u64, mut bytes: &[u8]) -> Result<()> {
    while !bytes.is_empty() {
        let len = write_fd(fd, bytes)?;
        if len == 0 {
            return Err(BROKEN_PIPE);
        }
        bytes = &bytes[len..];
    }
    Ok(())
}

pub fn close(fd: u64) -> Result<()> {
    result(unsafe { raw_syscall(FD_CLOSE, fd, 0, 0, 0) }).map(|_| ())
}

pub fn dup2(from: u64, to: u64) -> Result<u64> {
    result(unsafe { raw_syscall(FD_DUP2, from, to, 0, 0) }).map(|fd| fd as u64)
}

pub fn pipe() -> Result<[u64; 2]> {
    let mut fds = [0; 2];
    result(unsafe { raw_syscall(FD_PIPE, fds.as_mut_ptr() as u64, 0, 0, 0) })?;
    Ok(fds)
}

pub fn spawn_io(command: &str, stdio: [u64; 3]) -> Result<u64> {
    result(unsafe {
        raw_syscall(
            SPAWN_IO,
            command.as_ptr() as u64,
            command.len() as u64,
            stdio.as_ptr() as u64,
            0,
        )
    })
    .map(|pid| pid as u64)
}

pub fn seek(fd: u64, offset: i64, whence: u64) -> Result<usize> {
    result(unsafe { raw_syscall(FD_SEEK, fd, offset as u64, whence, 0) })
}

pub fn is_console(fd: u64) -> Result<bool> {
    result(unsafe { raw_syscall(FD_CONSOLE, fd, 0, 0, 0) }).map(|value| value != 0)
}

pub fn exit(code: i32) -> ! {
    unsafe {
        raw_syscall(EXIT, code as i64 as u64, 0, 0, 0);
    }
    loop {
        core::hint::spin_loop();
    }
}

pub fn yield_now() {
    let value = unsafe { raw_syscall(YIELD, 0, 0, 0, 0) };
    if value < 0 {
        fail("yield", value);
    }
}

pub fn monotonic_ms() -> Result<u64> {
    result(unsafe { raw_syscall(MONOTONIC_MS, 0, 0, 0, 0) }).map(|value| value as u64)
}

/// Unix epoch seconds from the RTC; returns an error if its date is unavailable.
pub fn unix_time() -> Result<u64> {
    result(unsafe { raw_syscall(UNIX_TIME, 0, 0, 0, 0) }).map(|value| value as u64)
}

pub fn cpu_current() -> Result<usize> {
    result(unsafe { raw_syscall(CPU_CURRENT, 0, 0, 0, 0) })
}

pub fn cpu_info(index: usize) -> Result<Option<CpuInfo>> {
    let mut info = CpuInfo::default();
    result(unsafe { raw_syscall(CPU_INFO, index as u64, &mut info as *mut _ as u64, 0, 0) })
        .map(|found| (found != 0).then_some(info))
}

pub fn read_key() -> Result<u8> {
    loop {
        if let Some(byte) = poll_key()? {
            return Ok(byte);
        } else {
            yield_now();
        }
    }
}

/// Nonblocking console key poll using READ_KEY (FD_READ intentionally blocks).
pub fn poll_key() -> Result<Option<u8>> {
    let value = unsafe { raw_syscall(READ_KEY, 0, 0, 0, 0) };
    if value == WOULD_BLOCK {
        Ok(None)
    } else {
        result(value).map(|value| Some(value as u8))
    }
}

pub fn spawn(command: &str) -> Result<u64> {
    result(unsafe { raw_syscall(SPAWN, command.as_ptr() as u64, command.len() as u64, 0, 0) })
        .map(|pid| pid as u64)
}

pub fn wait(pid: u64) -> Result<i32> {
    result(unsafe { raw_syscall(WAIT, pid, 0, 0, 0) }).map(|status| status as i32)
}

pub fn args(buffer: &mut [u8; MAX_ARGS]) -> Result<&str> {
    let len = result(unsafe {
        raw_syscall(
            GET_ARGS,
            buffer.as_mut_ptr() as u64,
            buffer.len() as u64,
            0,
            0,
        )
    })?;
    str::from_utf8(&buffer[..len]).map_err(|_| INVALID)
}

pub fn read_dir(path: &str, index: usize) -> Result<Option<DirectoryEntry>> {
    let mut entry = DirectoryEntry::EMPTY;
    let value = result(unsafe {
        raw_syscall(
            READ_DIR,
            path.as_ptr() as u64,
            path.len() as u64,
            index as u64,
            &mut entry as *mut DirectoryEntry as u64,
        )
    })?;
    Ok(if value == 0 { None } else { Some(entry) })
}

pub fn read_file(path: &str, buffer: &mut [u8]) -> Result<usize> {
    result(unsafe {
        raw_syscall(
            READ_FILE,
            path.as_ptr() as u64,
            path.len() as u64,
            buffer.as_mut_ptr() as u64,
            buffer.len() as u64,
        )
    })
}

pub fn memory_info() -> Result<MemoryInfo> {
    let mut info = MemoryInfo::default();
    result(unsafe { raw_syscall(MEMORY_INFO, &mut info as *mut MemoryInfo as u64, 0, 0, 0) })?;
    Ok(info)
}

pub fn process_info(index: usize) -> Result<Option<ProcessInfo>> {
    let mut info = ProcessInfo::EMPTY;
    let value = result(unsafe {
        raw_syscall(
            PROCESS_INFO,
            index as u64,
            &mut info as *mut ProcessInfo as u64,
            0,
            0,
        )
    })?;
    Ok(if value == 0 { None } else { Some(info) })
}

pub fn network_info() -> Result<NetworkInfo> {
    let mut info = NetworkInfo::default();
    result(unsafe { raw_syscall(NETWORK_INFO, &mut info as *mut NetworkInfo as u64, 0, 0, 0) })?;
    Ok(info)
}

pub fn network_config(config: &NetworkConfig) -> Result<()> {
    result(unsafe { raw_syscall(NETWORK_CONFIG, config as *const _ as u64, 0, 0, 0) })?;
    Ok(())
}

pub fn network_lease() -> Result<NetworkLease> {
    let mut lease = NetworkLease::default();
    result(unsafe { raw_syscall(NETWORK_LEASE, &mut lease as *mut _ as u64, 0, 0, 0) })?;
    Ok(lease)
}

pub fn link_up() -> Result<bool> {
    result(unsafe { raw_syscall(LINK_INFO, 0, 0, 0, 0) }).map(|value| value != 0)
}

pub fn link_set(up: bool) -> Result<()> {
    result(unsafe { raw_syscall(LINK_SET, u64::from(up), 0, 0, 0) }).map(|_| ())
}

pub fn address_clear() -> Result<()> {
    result(unsafe { raw_syscall(ADDRESS_CLEAR, 0, 0, 0, 0) }).map(|_| ())
}

pub fn route_entry(index: usize) -> Result<Option<RouteEntry>> {
    let mut entry = RouteEntry::default();
    let value = result(unsafe {
        raw_syscall(ROUTE_INFO, index as u64, &mut entry as *mut _ as u64, 0, 0)
    })?;
    Ok(if value == 0 { None } else { Some(entry) })
}

pub fn route_lookup(destination: [u8; 4]) -> Result<RouteEntry> {
    let mut entry = RouteEntry::default();
    result(unsafe {
        raw_syscall(
            ROUTE_LOOKUP,
            u32::from_be_bytes(destination) as u64,
            &mut entry as *mut _ as u64,
            0,
            0,
        )
    })?;
    Ok(entry)
}

pub fn route_change(operation: u64, entry: &RouteEntry) -> Result<()> {
    result(unsafe { raw_syscall(ROUTE_CHANGE, operation, entry as *const _ as u64, 0, 0) })
        .map(|_| ())
}

pub fn neighbor_change(operation: u64, entry: &ArpEntry) -> Result<()> {
    result(unsafe { raw_syscall(NEIGHBOR_CHANGE, operation, entry as *const _ as u64, 0, 0) })
        .map(|_| ())
}

pub fn socket_diagnostic(index: usize, all: bool) -> Result<Option<SocketDiagnostic>> {
    let mut info = SocketDiagnostic::default();
    let value = result(unsafe {
        raw_syscall(
            SOCKET_DIAGNOSTICS,
            index as u64,
            &mut info as *mut _ as u64,
            all as u64,
            0,
        )
    })?;
    Ok(if value == 0 { None } else { Some(info) })
}

pub fn arp_entry(index: usize) -> Result<Option<ArpEntry>> {
    let mut entry = ArpEntry::default();
    let value = result(unsafe {
        raw_syscall(
            ARP_INFO,
            index as u64,
            &mut entry as *mut ArpEntry as u64,
            0,
            0,
        )
    })?;
    Ok(if value == 0 { None } else { Some(entry) })
}

pub fn ping(destination: [u8; 4], sequence: u16, timeout_ms: u64) -> Result<PingReply> {
    let mut reply = PingReply::default();
    result(unsafe {
        raw_syscall(
            PING,
            u32::from_be_bytes(destination) as u64,
            u64::from(sequence),
            &mut reply as *mut PingReply as u64,
            timeout_ms,
        )
    })?;
    Ok(reply)
}

pub fn trace_probe(
    destination: [u8; 4],
    ttl: u8,
    sequence: u16,
    timeout_ms: u64,
) -> Result<TraceReply> {
    let mut reply = TraceReply::default();
    result(unsafe {
        raw_syscall(
            TRACE_PROBE,
            u32::from_be_bytes(destination) as u64,
            (u64::from(ttl) << 16) | u64::from(sequence),
            &mut reply as *mut _ as u64,
            timeout_ms,
        )
    })?;
    Ok(reply)
}

pub fn block_cache_info() -> Result<BlockCacheInfo> {
    let mut info = BlockCacheInfo::default();
    result(unsafe { raw_syscall(BLOCK_CACHE_INFO, &mut info as *mut _ as u64, 0, 0, 0) })?;
    Ok(info)
}

pub struct Socket {
    handle: u64,
}

impl Socket {
    pub fn new(kind: u64) -> Result<Self> {
        result(unsafe { raw_syscall(SOCKET, kind, 0, 0, 0) }).map(|handle| Self {
            handle: handle as u64,
        })
    }

    pub fn handle(&self) -> u64 {
        self.handle
    }

    pub fn shutdown_write(&self, timeout_ms: u64) -> Result<()> {
        let timeout_ms = crate::request::timeout(timeout_ms)?;
        result(unsafe { raw_syscall(SOCKET_SHUTDOWN_WRITE, self.handle, timeout_ms, 0, 0) })
            .map(|_| ())
    }

    pub fn bind(&self, address: SocketAddress) -> Result<()> {
        result(unsafe { raw_syscall(SOCKET_BIND, self.handle, &address as *const _ as u64, 0, 0) })
            .map(|_| ())
    }

    pub fn local_address(&self) -> Result<SocketAddress> {
        let mut address = SocketAddress::default();
        result(unsafe {
            raw_syscall(
                SOCKET_LOCAL,
                self.handle,
                &mut address as *mut _ as u64,
                0,
                0,
            )
        })?;
        Ok(address)
    }

    pub fn listen(&self, backlog: usize) -> Result<()> {
        result(unsafe { raw_syscall(SOCKET_LISTEN, self.handle, backlog as u64, 0, 0) }).map(|_| ())
    }

    pub fn try_accept(&self) -> Result<(Self, SocketAddress)> {
        let mut peer = SocketAddress::default();
        let handle = result(unsafe {
            raw_syscall(SOCKET_ACCEPT, self.handle, &mut peer as *mut _ as u64, 0, 0)
        })?;
        Ok((
            Self {
                handle: handle as u64,
            },
            peer,
        ))
    }

    /// Wait cooperatively in user space; zero timeout performs one nonblocking attempt.
    pub fn accept(&self, timeout_ms: u64) -> Result<(Self, SocketAddress)> {
        if timeout_ms > 5000 {
            return Err(INVALID);
        }
        let start = monotonic_ms()?;
        loop {
            match self.try_accept() {
                Err(WOULD_BLOCK) if timeout_ms != 0 => {
                    if monotonic_ms()?.saturating_sub(start) >= timeout_ms {
                        return Err(TIMED_OUT);
                    }
                    yield_now();
                }
                result => return result,
            }
        }
    }

    pub fn connect(&self, peer: SocketAddress, timeout_ms: u64) -> Result<()> {
        let timeout_ms = request::timeout(timeout_ms)?;
        result(unsafe {
            raw_syscall(
                SOCKET_CONNECT,
                self.handle,
                &peer as *const _ as u64,
                timeout_ms,
                0,
            )
        })
        .map(|_| ())
    }

    pub fn send_to(&self, peer: SocketAddress, bytes: &[u8], timeout_ms: u64) -> Result<usize> {
        let mut request = SocketIo {
            peer,
            buffer: bytes.as_ptr() as u64,
            length: bytes.len() as u64,
            timeout_ms,
        };
        result(request::socket_io(SOCKET_SEND, self.handle, &mut request))
    }

    pub fn send(&self, bytes: &[u8], timeout_ms: u64) -> Result<usize> {
        self.send_to(SocketAddress::default(), bytes, timeout_ms)
    }

    pub fn send_all(&self, mut bytes: &[u8], timeout_ms: u64) -> Result<()> {
        while !bytes.is_empty() {
            let sent = self.send(bytes, timeout_ms)?;
            if sent == 0 {
                return Err(CONNECTION_RESET);
            }
            bytes = &bytes[sent..];
        }
        Ok(())
    }

    pub fn recv_from(&self, buffer: &mut [u8], timeout_ms: u64) -> Result<(usize, SocketAddress)> {
        let mut request = SocketIo {
            peer: SocketAddress::default(),
            buffer: buffer.as_mut_ptr() as u64,
            length: buffer.len() as u64,
            timeout_ms,
        };
        let length = result(request::socket_io(SOCKET_RECV, self.handle, &mut request))?;
        Ok((length, request.peer))
    }

    pub fn recv(&self, buffer: &mut [u8], timeout_ms: u64) -> Result<usize> {
        self.recv_from(buffer, timeout_ms).map(|(length, _)| length)
    }

    pub fn recv_exact(&self, mut buffer: &mut [u8], timeout_ms: u64) -> Result<()> {
        while !buffer.is_empty() {
            let length = self.recv(buffer, timeout_ms)?;
            if length == 0 {
                return Err(CONNECTION_RESET);
            }
            buffer = &mut buffer[length..];
        }
        Ok(())
    }

    pub fn close(mut self) -> Result<()> {
        let handle = self.handle;
        self.handle = 0;
        result(unsafe { raw_syscall(SOCKET_CLOSE, handle, 1000, 0, 0) }).map(|_| ())
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        if self.handle != 0 {
            let value = unsafe { raw_syscall(SOCKET_CLOSE, self.handle, 0, 0, 0) };
            if value < 0 {
                println!(
                    "socket: cleanup failed: {} ({})",
                    error_message(value),
                    value
                );
            }
        }
    }
}

#[derive(Clone, Copy)]
pub struct Ipv4(pub [u8; 4]);

impl Ipv4 {
    pub fn parse(text: &str) -> Result<Self> {
        let mut address = [0; 4];
        let mut parts = text.split('.');
        for byte in &mut address {
            let part = parts.next().ok_or(INVALID)?;
            if part.is_empty() || part.len() > 3 || !part.bytes().all(|byte| byte.is_ascii_digit())
            {
                return Err(INVALID);
            }
            *byte = part.parse().map_err(|_| INVALID)?;
        }
        if parts.next().is_some() {
            return Err(INVALID);
        }
        Ok(Self(address))
    }
}

impl fmt::Display for Ipv4 {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        core::write!(
            formatter,
            "{}.{}.{}.{}",
            self.0[0],
            self.0[1],
            self.0[2],
            self.0[3]
        )
    }
}

pub struct MacAddress(pub [u8; 6]);

impl fmt::Display for MacAddress {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        core::write!(
            formatter,
            "{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
            self.0[0],
            self.0[1],
            self.0[2],
            self.0[3],
            self.0[4],
            self.0[5]
        )
    }
}

pub fn allocate_pages(count: usize) -> Result<*mut u8> {
    result(unsafe { raw_syscall(ALLOC_PAGES, count as u64, 0, 0, 0) })
        .map(|address| address as *mut u8)
}

pub fn create(path: &str, directory: bool) -> Result<()> {
    result(unsafe {
        raw_syscall(
            if directory { MAKE_DIR } else { CREATE_FILE },
            path.as_ptr() as u64,
            path.len() as u64,
            0,
            0,
        )
    })
    .map(|_| ())
}

pub fn write_file(path: &str, bytes: &[u8]) -> Result<()> {
    result(unsafe {
        raw_syscall(
            WRITE_FILE,
            path.as_ptr() as u64,
            path.len() as u64,
            bytes.as_ptr() as u64,
            bytes.len() as u64,
        )
    })
    .map(|_| ())
}

pub fn halt() -> ! {
    let value = unsafe { raw_syscall(HALT, 0, 0, 0, 0) };
    fail("halt returned", value)
}

pub fn storage_info() -> Result<StorageInfo> {
    let mut info = StorageInfo::default();
    result(unsafe { raw_syscall(STORAGE_INFO, &mut info as *mut _ as u64, 0, 0, 0) })?;
    Ok(info)
}

pub fn storage_flush() -> Result<()> {
    result(unsafe { raw_syscall(STORAGE_FLUSH, 0, 0, 0, 0) }).map(|_| ())
}

pub fn name(bytes: &[u8]) -> Result<&str> {
    let end = bytes
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(bytes.len());
    str::from_utf8(&bytes[..end]).map_err(|_| INVALID)
}

pub fn error_message(error: i64) -> &'static str {
    match error {
        INVALID => "invalid argument, address or executable",
        NOT_FOUND => "not found",
        NO_MEMORY => "memory or filesystem capacity exhausted",
        TOO_LARGE => "input too large",
        NOT_DIR => "not a directory",
        IS_DIR => "is a directory",
        EXISTS => "already exists",
        READ_ONLY => "read-only executable or filesystem",
        NO_PROCESS => "no child process or process slots exhausted",
        WOULD_BLOCK => "would block",
        NETWORK_DOWN => "network interface unavailable",
        NETWORK_FULL => "network table full",
        DHCP_NAK => "DHCP server rejected the lease",
        TIMED_OUT => "device or network request timed out",
        HOST_UNREACHABLE => "destination unreachable",
        TTL_EXPIRED => "TTL expired",
        BAD_SOCKET => "invalid or foreign socket handle",
        ADDRESS_IN_USE => "local port already in use",
        NOT_CONNECTED => "socket is not connected",
        CONNECTION_REFUSED => "connection refused",
        CONNECTION_RESET => "connection reset or premature EOF",
        DNS_ERROR => "invalid DNS response or DNS server failure",
        DNS_NOT_FOUND => "DNS name or IPv4 record not found",
        BAD_FD => "invalid descriptor or access mode",
        BROKEN_PIPE => "broken pipe",
        NO_FDS => "descriptor or pipe capacity exhausted",
        UNAVAILABLE => "required platform service unavailable",
        DISK_MISSING => "storage device unavailable",
        DISK_IO => "storage I/O failed",
        FS_CORRUPT => "invalid, corrupt or unclean MinikFS image",
        FS_VERSION => "unsupported MinikFS version",
        NOT_EMPTY => "directory not empty",
        CROSS_DEVICE => "cross-filesystem rename",
        DISK_FULL => "persistent filesystem full",
        FS_UNMOUNTED => "persistent filesystem not mounted",
        NO_TASK => "no thread or task slots exhausted",
        DEADLOCK => "self, leader or cyclic thread join",
        BUSY => "resource already owned or wait already claimed",
        NO_SOCKETS => "socket table or listen backlog exhausted",
        NOT_LISTENING => "socket is not listening",
        PERMISSION => "permission denied",
        QUOTA => "resource quota exceeded",
        NO_GROUP => "resource group not found",
        GROUP_FULL => "resource group table full",
        _ => "unknown error",
    }
}

pub fn fail(operation: &str, error: i64) -> ! {
    eprint(core::format_args!(
        "{}: {} ({})\n",
        operation,
        error_message(error),
        error
    ));
    exit(1)
}

pub fn require<T>(value: Result<T>, operation: &str) -> T {
    match value {
        Ok(value) => value,
        Err(error) => fail(operation, error),
    }
}

pub fn print(arguments: fmt::Arguments<'_>) {
    print_to(1, arguments);
}

pub fn eprint(arguments: fmt::Arguments<'_>) {
    print_to(2, arguments);
}

fn print_to(fd: u64, arguments: fmt::Arguments<'_>) {
    struct Console(u64);
    impl Write for Console {
        fn write_str(&mut self, text: &str) -> fmt::Result {
            write_all(self.0, text.as_bytes()).map_err(|error| {
                if self.0 != 2 {
                    eprint(core::format_args!(
                        "output: {} ({})\n",
                        error_message(error),
                        error
                    ));
                }
                fmt::Error
            })
        }
    }
    if Console(fd).write_fmt(arguments).is_err() {
        exit(1);
    }
}

#[macro_export]
macro_rules! print {
    ($($arg:tt)*) => { $crate::print(core::format_args!($($arg)*)) };
}

#[macro_export]
macro_rules! println {
    () => { $crate::print!("\n") };
    ($($arg:tt)*) => { $crate::print!("{}\n", core::format_args!($($arg)*)) };
}

#[macro_export]
macro_rules! eprintln {
    ($($arg:tt)*) => { $crate::eprint(core::format_args!("{}\n", core::format_args!($($arg)*))) };
}

#[macro_export]
macro_rules! entry {
    ($main:path) => {
        #[no_mangle]
        pub extern "C" fn _start() -> ! {
            $crate::exit($main())
        }
    };
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
    println!("user panic: {}", info);
    exit(101)
}
