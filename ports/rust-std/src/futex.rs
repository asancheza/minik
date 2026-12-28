use crate::sync::atomic::Atomic;
use crate::sys::pal::{milliseconds, syscall};
use crate::time::Duration;

pub type Futex = Atomic<u32>;
pub type Primitive = u32;
pub type SmallFutex = Atomic<u32>;
pub type SmallPrimitive = u32;

pub fn futex_wait(word: &Atomic<u32>, expected: u32, timeout: Option<Duration>) -> bool {
    if timeout == Some(Duration::ZERO) {
        return false;
    }
    let deadline = timeout.map(|duration| {
        let now = unsafe { syscall(66, 0, 0, 0, 0) };
        rtassert!(now >= 0);
        (now as u64).saturating_add(milliseconds(duration))
    });
    loop {
        let milliseconds = match deadline {
            None => 0,
            Some(deadline) => {
                let now = unsafe { syscall(66, 0, 0, 0, 0) };
                rtassert!(now >= 0);
                let remaining = deadline.saturating_sub(now as u64);
                if remaining == 0 {
                    return false;
                }
                remaining.min(60_000)
            }
        };
        let result = unsafe { syscall(53, word.as_ptr() as u64, expected as u64, milliseconds, 0) };
        match result {
            0 | -11 | -275 => return true,
            -13 => continue,
            _ => rtabort!("Minik futex_wait failed: {result}"),
        }
    }
}

pub fn futex_wake(word: &Atomic<u32>) -> bool {
    let result = unsafe { syscall(54, word.as_ptr() as u64, 1, 0, 0) };
    rtassert!(result >= 0);
    result > 0
}

pub fn futex_wake_all(word: &Atomic<u32>) {
    let result = unsafe { syscall(54, word.as_ptr() as u64, 32, 0, 0) };
    rtassert!(result >= 0);
}
