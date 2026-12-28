//! Minik queued-signal notifications, consumed by ctrlc's original handler thread.
#[path = "minik-native.rs"]
mod native;
use minik_abi as abi;
use std::{fmt, io, time::Duration};
use std::sync::atomic::{AtomicU64, Ordering};

static DELIVERED: AtomicU64 = AtomicU64::new(0);
pub fn delivered_signals() -> u64 {
    DELIVERED.load(Ordering::Acquire)
}

pub type Signal = u64;
#[allow(non_camel_case_types)]
#[derive(Debug)]
pub enum Error {
    EEXIST,
    System(io::Error),
}
impl PartialEq for Error {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::EEXIST, Self::EEXIST) => true,
            (Self::System(left), Self::System(right)) => {
                left.kind() == right.kind()
                    && left.raw_os_error() == right.raw_os_error()
                    && left.to_string() == right.to_string()
            }
            _ => false,
        }
    }
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EEXIST => f.write_str("Minik signal handler already installed"),
            Self::System(error) => error.fmt(f),
        }
    }
}
impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::System(error) => Some(error),
            Self::EEXIST => None,
        }
    }
}
const MASK: u64 = (1 << abi::SIGNAL_INT)
    | if cfg!(feature = "termination") {
        (1 << abi::SIGNAL_HUP) | (1 << abi::SIGNAL_TERM)
    } else {
        0
    };

// Minik has one process-wide notification mask, not POSIX sigaction handlers.
// This backend exclusively owns that mask; native callers must not install a
// second independent SIGNAL_TAKE consumer.
pub unsafe fn init_os_handler(_overwrite: bool) -> Result<(), Error> {
    prepare_os_handler().map_err(Error::System)
}
pub fn prepare_os_handler() -> io::Result<()> {
    native::call(abi::SIGNAL_MASK, MASK, 0, 0)
        .map(|_| ())
}
pub fn rollback_os_handler() -> io::Result<()> {
    native::call(abi::SIGNAL_MASK, 0, 0, 0).map(|_| ())
}
pub unsafe fn block_ctrl_c() -> Result<(), Error> {
    loop {
        let signals = native::call(abi::SIGNAL_TAKE, 0, 0, 0).map_err(Error::System)? as u64 & MASK;
        if signals != 0 {
            DELIVERED.store(signals, Ordering::Release);
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}
