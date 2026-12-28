//! Opt-in cooperative network cancellation for one owning native task.
//! Other tasks and ordinary synchronous clients keep their existing behavior.
use crate::{monotonic_ms, raw_syscall, Result, SocketIo};
use core::{
    marker::PhantomData,
    sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, AtomicU8, Ordering},
};

static ACTIVE: AtomicPtr<Control> = AtomicPtr::new(core::ptr::null_mut());
static OWNER: AtomicU64 = AtomicU64::new(0);

pub struct Control {
    cancelled: AtomicBool,
    deadline: AtomicU64,
    stage: AtomicU8,
}

impl Control {
    pub const fn new() -> Self {
        Self {
            cancelled: AtomicBool::new(false),
            deadline: AtomicU64::new(0),
            stage: AtomicU8::new(0),
        }
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    pub fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    pub fn stage(&self) -> &'static str {
        match self.stage.load(Ordering::Acquire) {
            1 => "DNS",
            2 => "CONNECT",
            3 => "TLS",
            4 => "HTTP SEND",
            5 => "HTTP HEADERS",
            6 => "HTTP BODY",
            _ => "DOCUMENT / RESOURCES",
        }
    }

    /// The caller retains this control until the returned scope is dropped.
    pub fn enter(&self, budget_ms: u64) -> Result<Scope<'_>> {
        let deadline = monotonic_ms()?.saturating_add(budget_ms);
        ACTIVE
            .compare_exchange(
                core::ptr::null_mut(),
                self as *const Self as *mut Self,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .map_err(|_| crate::WOULD_BLOCK)?;
        self.deadline.store(deadline, Ordering::Release);
        OWNER.store(crate::thread::id(), Ordering::Release);
        Ok(Scope { _control: self, _owner: PhantomData })
    }
}

pub struct Scope<'a> {
    _control: &'a Control,
    _owner: PhantomData<*mut ()>,
}

impl Drop for Scope<'_> {
    fn drop(&mut self) {
        OWNER.store(0, Ordering::Release);
        ACTIVE.store(core::ptr::null_mut(), Ordering::Release);
    }
}

fn current() -> Option<&'static Control> {
    let owner = OWNER.load(Ordering::Acquire);
    if owner == 0 || owner != crate::thread::id() {
        return None;
    }
    let pointer = ACTIVE.load(Ordering::Acquire);
    // Only the owning task can obtain this reference; its Scope borrows Control.
    unsafe { pointer.as_ref() }
}

pub fn check() -> Result<()> {
    if let Some(control) = current() {
        if control.cancelled() {
            return Err(crate::UNAVAILABLE);
        }
        if monotonic_ms()? >= control.deadline.load(Ordering::Acquire) {
            return Err(crate::TIMED_OUT);
        }
    }
    Ok(())
}

pub fn stage(value: u8, host: &str) -> Result<()> {
    check()?;
    if let Some(control) = current() {
        control.stage.store(value, Ordering::Release);
        crate::println!(
            "request: stage={} host={} ms={}",
            control.stage(),
            host,
            monotonic_ms()?
        );
    }
    Ok(())
}

pub fn timeout(original: u64) -> Result<u64> {
    check()?;
    if let Some(control) = current() {
        Ok(original.min(
            control
                .deadline
                .load(Ordering::Acquire)
                .saturating_sub(monotonic_ms()?)
                .max(1),
        ))
    } else {
        Ok(original)
    }
}

/// A suspended syscall holds the kernel's per-process I/O lease. Never hold it
/// while waiting for receive data: poll without waiting, then sleep this task.
/// TCP sends keep their original ACK/partial-send semantics and are not retried.
pub(crate) fn socket_io(operation: u64, handle: u64, request: &mut SocketIo) -> i64 {
    if current().is_none() {
        return unsafe { raw_syscall(operation, handle, request as *mut SocketIo as u64, 0, 0) };
    }
    if let Err(error) = check() {
        return error;
    }
    if operation != crate::SOCKET_RECV || request.timeout_ms == 0 {
        request.timeout_ms = match timeout(request.timeout_ms) {
            Ok(wait) => wait,
            Err(error) => return error,
        };
        return unsafe { raw_syscall(operation, handle, request as *mut SocketIo as u64, 0, 0) };
    }
    let start = match monotonic_ms() {
        Ok(now) => now,
        Err(error) => return error,
    };
    let original = request.timeout_ms;
    loop {
        if let Err(error) = check() {
            return error;
        }
        let elapsed = match monotonic_ms() {
            Ok(now) => now.saturating_sub(start),
            Err(error) => return error,
        };
        if elapsed >= original {
            return crate::TIMED_OUT;
        }
        request.timeout_ms = 0;
        let result =
            unsafe { raw_syscall(operation, handle, request as *mut SocketIo as u64, 0, 0) };
        if !matches!(result, crate::TIMED_OUT | crate::WOULD_BLOCK) {
            return result;
        }
        if let Err(error) = crate::thread::sleep_ms((original - elapsed).min(10)) {
            return error;
        }
    }
}
