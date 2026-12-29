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
    cpu_only: AtomicBool,
    deadline: AtomicU64,
    stage: AtomicU8,
    started: AtomicU64,
    bytes: AtomicU64,
    expected: AtomicU64,
    status: AtomicU64,
    resources: AtomicU64,
}

impl Control {
    pub const fn new() -> Self {
        Self {
            cancelled: AtomicBool::new(false),
            cpu_only: AtomicBool::new(false),
            deadline: AtomicU64::new(0),
            stage: AtomicU8::new(0),
            started: AtomicU64::new(0),
            bytes: AtomicU64::new(0),
            expected: AtomicU64::new(0),
            status: AtomicU64::new(0),
            resources: AtomicU64::new(0),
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
            7 => "HTML PARSE",
            8 => "CSS RESOURCES",
            9 => "SCRIPT RESOURCES / VM",
            10 => "CSS CASCADE / LAYOUT",
            11 => "VISIBLE FONTS",
            12 => "VISIBLE IMAGES",
            _ => "DOCUMENT / RESOURCES",
        }
    }

    pub fn progress(&self, now: u64) -> Progress {
        let started = self.started.load(Ordering::Acquire);
        Progress {
            elapsed_ms: if self.deadline.load(Ordering::Acquire) == 0 {
                0
            } else {
                now.saturating_sub(started)
            },
            bytes: self.bytes.load(Ordering::Acquire),
            expected: self.expected.load(Ordering::Acquire),
            status: self.status.load(Ordering::Acquire),
            resources: self.resources.load(Ordering::Acquire),
        }
    }

    /// The caller retains this control until the returned scope is dropped.
    pub fn enter(&self, budget_ms: u64) -> Result<Scope<'_>> {
        let started = monotonic_ms()?;
        let deadline = started.saturating_add(budget_ms);
        ACTIVE
            .compare_exchange(
                core::ptr::null_mut(),
                self as *const Self as *mut Self,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .map_err(|_| crate::WOULD_BLOCK)?;
        self.deadline.store(deadline, Ordering::Release);
        self.started.store(started, Ordering::Release);
        self.bytes.store(0, Ordering::Relaxed);
        self.expected.store(0, Ordering::Relaxed);
        self.status.store(0, Ordering::Relaxed);
        self.resources.store(0, Ordering::Relaxed);
        self.stage.store(0, Ordering::Release);
        OWNER.store(crate::thread::id(), Ordering::Release);
        Ok(Scope { _control: self, _owner: PhantomData })
    }
}

pub struct Progress {
    pub elapsed_ms: u64,
    /// Decoded HTTP body bytes accepted by the sink across all resources.
    pub bytes: u64,
    /// Latest response Content-Length, or zero when absent/unknown.
    pub expected: u64,
    pub status: u64,
    pub resources: u64,
}

pub struct Scope<'a> {
    _control: &'a Control,
    _owner: PhantomData<*mut ()>,
}

impl Scope<'_> {
    /// Reserve part of the resource deadline, preserving CPU-only accounting.
    pub fn reserve_completion<T>(&self, milliseconds: u64, work: impl FnOnce() -> T) -> T {
        struct Restore<'a>(&'a Control, u64);
        impl Drop for Restore<'_> {
            fn drop(&mut self) {
                let deadline = self.0.deadline.load(Ordering::Acquire);
                self.0.deadline.store(deadline.saturating_add(self.1), Ordering::Release);
            }
        }
        let deadline = self._control.deadline.load(Ordering::Acquire);
        let _restore = Restore(self._control, deadline.min(milliseconds));
        self._control
            .deadline
            .store(deadline.saturating_sub(milliseconds), Ordering::Release);
        work()
    }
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
        if control.cpu_only.load(Ordering::Acquire) {
            return Err(crate::WOULD_BLOCK);
        }
        if monotonic_ms()? >= control.deadline.load(Ordering::Acquire) {
            return Err(crate::TIMED_OUT);
        }
    }
    Ok(())
}

/// CPU work must supply its own operation limits; cancellation remains active.
pub fn check_work() -> Result<()> {
    if let Some(control) = current() {
        if control.cancelled() {
            return Err(crate::UNAVAILABLE);
        }
        if !control.cpu_only.load(Ordering::Acquire)
            && monotonic_ms()? >= control.deadline.load(Ordering::Acquire)
        {
            return Err(crate::TIMED_OUT);
        }
    }
    Ok(())
}

/// Run operation-bounded computation without consuming the resource deadline.
/// Network admission is disabled inside the closure, including nested calls.
pub fn cpu_only<T>(work: impl FnOnce() -> T) -> Result<T> {
    let Some(control) = current() else { return Ok(work()) };
    if control.cancelled() {
        return Err(crate::UNAVAILABLE);
    }
    if control.cpu_only.load(Ordering::Acquire) {
        return Ok(work());
    }
    struct Restore<'a>(&'a Control);
    impl Drop for Restore<'_> {
        fn drop(&mut self) {
            self.0.cpu_only.store(false, Ordering::Release);
        }
    }
    let started = monotonic_ms()?;
    let restore = Restore(control);
    control.cpu_only.store(true, Ordering::Release);
    let result = work();
    let elapsed = monotonic_ms()?.saturating_sub(started);
    let deadline = control.deadline.load(Ordering::Acquire);
    control.deadline.store(deadline.saturating_add(elapsed), Ordering::Release);
    drop(restore);
    Ok(result)
}

pub fn stage(value: u8, host: &str) -> Result<()> {
    check()?;
    if let Some(control) = current() {
        control.stage.store(value, Ordering::Release);
        if value == 1 {
            control.resources.fetch_add(1, Ordering::Relaxed);
            control.expected.store(0, Ordering::Relaxed);
            control.status.store(0, Ordering::Relaxed);
        }
        crate::println!(
            "request: stage={} host={} ms={}",
            control.stage(),
            host,
            monotonic_ms()?
        );
    }
    Ok(())
}

pub fn phase(value: u8) {
    if let Some(control) = current() {
        control.stage.store(value, Ordering::Release);
        match monotonic_ms() {
            Ok(now) => crate::println!("request: phase={} ms={}", control.stage(), now),
            Err(error) => crate::eprintln!("request: phase clock error {}", error),
        }
    }
}

pub(crate) fn response(status: u16, expected: Option<usize>) {
    if let Some(control) = current() {
        control.status.store(u64::from(status), Ordering::Release);
        control.expected.store(expected.unwrap_or(0) as u64, Ordering::Release);
    }
}

pub(crate) fn received(bytes: usize) {
    if let Some(control) = current() {
        control.bytes.fetch_add(bytes as u64, Ordering::Relaxed);
    }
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
