#![no_std]

use core::{
    arch::asm,
    fmt::{self, Write},
    str,
};
pub use minik_abi::*;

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
    result(unsafe { raw_syscall(WRITE, bytes.as_ptr() as u64, bytes.len() as u64, 0, 0) })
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

pub fn read_key() -> Result<u8> {
    loop {
        let value = unsafe { raw_syscall(READ_KEY, 0, 0, 0, 0) };
        if value == WOULD_BLOCK {
            yield_now();
        } else {
            return result(value).map(|value| value as u8);
        }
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
        READ_ONLY => "read-only executable",
        NO_PROCESS => "no child process or process slots exhausted",
        WOULD_BLOCK => "would block",
        NETWORK_DOWN => "network interface unavailable",
        TIMED_OUT => "network request timed out",
        HOST_UNREACHABLE => "destination unreachable",
        TTL_EXPIRED => "TTL expired",
        _ => "unknown error",
    }
}

pub fn fail(operation: &str, error: i64) -> ! {
    println!("{}: {} ({})", operation, error_message(error), error);
    exit(1)
}

pub fn require<T>(value: Result<T>, operation: &str) -> T {
    match value {
        Ok(value) => value,
        Err(error) => fail(operation, error),
    }
}

pub fn print(arguments: fmt::Arguments<'_>) {
    struct Console;
    impl Write for Console {
        fn write_str(&mut self, text: &str) -> fmt::Result {
            match write(text.as_bytes()) {
                Ok(length) if length == text.len() => Ok(()),
                _ => Err(fmt::Error),
            }
        }
    }
    if Console.write_fmt(arguments).is_err() {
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
