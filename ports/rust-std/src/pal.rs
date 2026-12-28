use crate::io;
use core::arch::asm;

pub unsafe fn syscall(number: u64, a: u64, b: u64, c: u64, d: u64) -> i64 {
    let value: i64;
    unsafe {
        asm!("int 0x80", inlateout("rax") number => value,
             in("rdi") a, in("rsi") b, in("rdx") c, in("r10") d);
    }
    value
}

pub fn checked(value: i64) -> io::Result<usize> {
    if value < 0 {
        Err(io::Error::from_raw_os_error(value as i32))
    } else {
        Ok(value as usize)
    }
}

pub fn milliseconds(duration: crate::time::Duration) -> u64 {
    u64::try_from(duration.as_nanos().div_ceil(1_000_000)).unwrap_or(u64::MAX)
}

pub fn text_vector<const N: usize>(number: u64, limit: u64) -> io::Result<Vec<String>> {
    // ABI TextVector: count, used, counted NUL-terminated UTF-8 bytes.
    #[repr(C)]
    struct Vector<const N: usize> {
        count: u64,
        used: u64,
        bytes: [u8; N],
    }
    // Integer fields and byte arrays admit zero initialization without a stack copy.
    let mut vector = unsafe { Box::<Vector<N>>::new_zeroed().assume_init() };
    checked(unsafe { syscall(number, (&raw mut *vector) as u64, 0, 0, 0) })?;
    if vector.used > N as u64 || vector.count > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid Minik text vector bounds",
        ));
    }
    let bytes = &vector.bytes[..vector.used as usize];
    if (!bytes.is_empty() && bytes.last() != Some(&0))
        || bytes.iter().filter(|&&byte| byte == 0).count() as u64 != vector.count
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid Minik text vector terminators",
        ));
    }
    bytes
        .split(|&byte| byte == 0)
        .take(vector.count as usize)
        .map(|text| {
            crate::str::from_utf8(text)
                .map(String::from)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
        })
        .collect()
}

pub fn unsupported<T>() -> io::Result<T> {
    Err(unsupported_err())
}

pub fn unsupported_err() -> io::Error {
    io::Error::UNSUPPORTED_PLATFORM
}

pub unsafe fn init(_: isize, _: *const *const u8, _: u8) {}

pub unsafe fn cleanup() {
    unsafe { crate::sys::thread_local::key::run_dtors() };
}

pub fn abort_internal() -> ! {
    unsafe { syscall(3, 127, 0, 0, 0) };
    core::intrinsics::abort_immediate()
}
