//! Descriptor operations used by native GUI clients; no PTY endpoint API.
use crate::*;

fn call(number: u64, a: u64, b: u64, c: u64) -> Result<usize> {
    result(unsafe { raw_syscall(number, a, b, c, 0) })
}

pub fn flags(fd: u64, value: Option<u64>) -> Result<u64> {
    call(FD_FLAGS, fd, value.unwrap_or(0), u64::from(value.is_some())).map(|n| n as u64)
}

pub fn count() -> Result<usize> {
    call(FD_COUNT, 0, 0, 0)
}

pub fn poll(fds: &mut [PollFd], timeout_ms: i64) -> Result<usize> {
    call(FD_POLL, fds.as_mut_ptr() as u64, fds.len() as u64, timeout_ms as u64)
}
