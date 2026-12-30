//! Deterministic control-flow tests of the production syscall body, not RNG quality tests.
#![allow(static_mut_refs)]
#![deny(unnameable_test_items)]

use minik_abi::{INTERRUPTED, INVALID, UNAVAILABLE, WOULD_BLOCK};
use std::{
    future::Future,
    sync::Mutex,
    task::{Context, Poll, Waker},
};

const EINVAL: i64 = -1004;
const ENOSYS: i64 = -1001;
const EFAULT: i64 = -1002;
const BASE: u64 = 4096;
static LOCK: Mutex<()> = Mutex::new(());

macro_rules! log {
    ($($arg:tt)*) => { eprint!($($arg)*); };
}

#[path = "../kernel/src/process/linux/random.rs"]
mod random;

struct Space {
    bytes: [u8; 1024],
}
impl Space {
    fn check_write(&self, address: u64, length: usize) -> Result<(), i64> {
        let offset = address.checked_sub(BASE).ok_or(INVALID)? as usize;
        if offset
            .checked_add(length)
            .is_none_or(|end| unsafe { end > STATE.writable })
        {
            Err(INVALID)
        } else {
            Ok(())
        }
    }
    fn write(&mut self, address: u64, bytes: &[u8]) -> Result<(), i64> {
        self.check_write(address, bytes.len())?;
        let offset = (address - BASE) as usize;
        if unsafe { STATE.write_failure == Some(offset) } {
            return Err(INVALID);
        }
        self.bytes[offset..offset + bytes.len()].copy_from_slice(bytes);
        Ok(())
    }
}
struct Process {
    space: Space,
    signals: u64,
}
static mut PROCESSES: [Process; 1] = [Process {
    space: Space {
        bytes: [0xa5; 1024],
    },
    signals: 0,
}];

struct State {
    calls: usize,
    unavailable_from: usize,
    writable: usize,
    write_failure: Option<usize>,
    yields: usize,
    ready_on_yield: bool,
    pending: bool,
    signal_on_yield: bool,
    signal_after_chunk: bool,
}
impl State {
    const EMPTY: Self = Self {
        calls: 0,
        unavailable_from: usize::MAX,
        writable: 1024,
        write_failure: None,
        yields: 0,
        ready_on_yield: false,
        pending: false,
        signal_on_yield: false,
        signal_after_chunk: false,
    };
}
static mut STATE: State = State::EMPTY;

fn current() -> usize {
    0
}
fn pointer_error(error: i64) -> i64 {
    if error == INVALID {
        EFAULT
    } else {
        error
    }
}
mod memory {
    pub const USER_LIMIT: u64 = 8192;
}
mod process {
    pub fn cancelling() -> bool {
        unsafe { super::STATE.pending }
    }
}
mod security {
    pub fn random(bytes: &mut [u8]) -> Result<(), i64> {
        unsafe {
            let state = &mut super::STATE;
            state.calls += 1;
            bytes.fill(0x42);
            if state.calls >= state.unavailable_from {
                Err(super::UNAVAILABLE)
            } else {
                Ok(())
            }
        }
    }
}
mod jobs {
    pub async fn cooperate() {
        unsafe {
            let state = &mut super::STATE;
            state.yields += 1;
            assert!(
                state.yields < 4,
                "blocking operation failed to resume or cancel"
            );
            if state.ready_on_yield {
                state.unavailable_from = usize::MAX;
            }
            if state.signal_on_yield {
                state.pending = true;
            }
        }
    }
    pub async fn bounded_step() {
        unsafe {
            if super::STATE.signal_after_chunk {
                super::STATE.pending = true;
            }
        }
    }
}
fn run(future: impl Future<Output = Result<i64, i64>>) -> Result<i64, i64> {
    let mut future = std::pin::pin!(future);
    match future
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Ready(value) => value,
        Poll::Pending => panic!("test stand-ins must complete in one host poll"),
    }
}
fn reset() {
    unsafe {
        STATE = State::EMPTY;
        PROCESSES[0].space.bytes.fill(0xa5);
        PROCESSES[0].signals = 0;
    }
}

#[test]
fn unavailable_nonblock_never_copies_partial_provider_output() {
    let _guard = LOCK.lock().unwrap();
    reset();
    unsafe {
        STATE.unavailable_from = 1;
    }
    assert_eq!(run(random::read(BASE, 32, 1)), Err(WOULD_BLOCK));
    unsafe {
        assert_eq!(STATE.yields, 0);
        assert_eq!(PROCESSES[0].space.bytes, [0xa5; 1024]);
    }
}
#[test]
fn unavailable_blocking_retries_or_is_interrupted_without_fake_success() {
    let _guard = LOCK.lock().unwrap();
    reset();
    unsafe {
        STATE.unavailable_from = 1;
        STATE.ready_on_yield = true;
    }
    assert_eq!(run(random::read(BASE, 32, 0)), Ok(32));
    unsafe {
        assert_eq!(STATE.yields, 1);
        assert_eq!(STATE.calls, 2);
    }
    reset();
    unsafe {
        STATE.unavailable_from = 1;
        STATE.signal_on_yield = true;
    }
    assert_eq!(run(random::read(BASE, 32, 0)), Err(INTERRUPTED));
    unsafe {
        assert_eq!(PROCESSES[0].space.bytes, [0xa5; 1024]);
    }
}
#[test]
fn initialized_small_reads_ignore_pending_native_cancel_and_preserve_canaries() {
    let _guard = LOCK.lock().unwrap();
    reset();
    unsafe {
        STATE.pending = true;
    }
    assert_eq!(run(random::read(BASE + 1, 256, 0)), Ok(256));
    unsafe {
        assert_eq!(&PROCESSES[0].space.bytes[1..257], &[0x42; 256]);
        assert_eq!(PROCESSES[0].space.bytes[0], 0xa5);
        assert_eq!(&PROCESSES[0].space.bytes[257..], &[0xa5; 767]);
    }
}
#[test]
fn native_pending_signal_interrupts_a_large_request_before_copying() {
    let _guard = LOCK.lock().unwrap();
    reset();
    unsafe {
        PROCESSES[0].signals = 1;
    }
    assert_eq!(run(random::read(BASE, 1024, 0)), Err(INTERRUPTED));
    unsafe {
        assert_eq!(STATE.calls, 0);
        assert_eq!(PROCESSES[0].space.bytes, [0xa5; 1024]);
    }
}
#[test]
fn interrupted_large_read_reports_only_copied_prefix() {
    let _guard = LOCK.lock().unwrap();
    reset();
    unsafe {
        STATE.signal_after_chunk = true;
    }
    assert_eq!(run(random::read(BASE, 1024, 0)), Ok(256));
    unsafe {
        assert_eq!(&PROCESSES[0].space.bytes[256..], &[0xa5; 768]);
    }
}
#[test]
fn large_reads_report_prefix_on_source_or_user_copy_failure() {
    let _guard = LOCK.lock().unwrap();
    for mode in 0..3 {
        reset();
        unsafe {
            match mode {
                0 => STATE.unavailable_from = 2,
                1 => STATE.writable = 256,
                _ => STATE.write_failure = Some(256),
            }
        }
        assert_eq!(run(random::read(BASE, 1024, 1)), Ok(256));
        unsafe {
            assert_eq!(&PROCESSES[0].space.bytes[256..], &[0xa5; 768]);
        }
    }
}
#[test]
fn flags_and_zero_length_range_are_checked_before_provider() {
    let _guard = LOCK.lock().unwrap();
    reset();
    assert_eq!(run(random::read(1, 0, 8)), Err(EINVAL));
    assert_eq!(run(random::read(BASE, 1, 6)), Err(EINVAL));
    assert_eq!(run(random::read(BASE, 1, 2)), Err(ENOSYS));
    assert_eq!(run(random::read(BASE, 1, 4)), Err(ENOSYS));
    assert_eq!(run(random::read(u64::MAX, 0, 0)), Err(EFAULT));
    assert_eq!(run(random::read(0, 0, 0)), Ok(0));
    unsafe {
        assert_eq!(STATE.calls, 0);
    }
}
