//! Native shared-address-space threads with x87/SSE2 state. No TLS or unwinding.
use crate::{raw_syscall, result, Result, THREAD_CREATE, THREAD_EXIT, THREAD_JOIN};
use core::{
    arch::global_asm,
    cell::UnsafeCell,
    marker::PhantomData,
    ops::{Deref, DerefMut},
    sync::atomic::{AtomicU32, Ordering},
};

global_asm!(
    ".global minik_thread_return",
    "minik_thread_return:",
    "mov rdi, rax",
    "mov rax, 50",
    "int 0x80",
    "ud2",
);
extern "C" {
    fn minik_thread_return();
}

pub struct Thread {
    tid: u64,
}

impl Thread {
    pub fn spawn(entry: extern "C" fn(usize) -> i64, argument: usize) -> Result<Self> {
        result(unsafe {
            raw_syscall(
                THREAD_CREATE,
                entry as usize as u64,
                argument as u64,
                minik_thread_return as usize as u64,
                0,
            )
        })
        .map(|tid| Self { tid: tid as u64 })
    }

    pub fn id(&self) -> u64 {
        self.tid
    }

    /// Relinquish the join result; the kernel reaps this task on completion.
    pub fn detach(self) -> Result<()> {
        result(unsafe { raw_syscall(crate::THREAD_DETACH, self.tid, 0, 0, 0) }).map(|_| ())
    }

    /// Dropping a handle does not detach/reap its task; join before process exit.
    pub fn join(self) -> Result<i64> {
        let mut code = 0i64;
        result(unsafe { raw_syscall(THREAD_JOIN, self.tid, &mut code as *mut i64 as u64, 0, 0) })?;
        Ok(code)
    }
}

pub fn id() -> u64 {
    let value = unsafe { raw_syscall(crate::TASK_ID, 0, 0, 0, 0) };
    if value < 0 {
        crate::fail("task id", value);
    }
    value as u64
}

/// Ends just this task. Destructors do not run; `crate::exit` ends the process.
pub fn exit(value: i64) -> ! {
    unsafe {
        raw_syscall(THREAD_EXIT, value as u64, 0, 0, 0);
    }
    loop {
        core::hint::spin_loop();
    }
}

pub fn sleep_ms(milliseconds: u64) -> Result<()> {
    result(unsafe { raw_syscall(crate::SLEEP_MS, milliseconds, 0, 0, 0) }).map(|_| ())
}

pub fn futex_wait(word: &AtomicU32, expected: u32, timeout_ms: u64) -> Result<()> {
    result(unsafe {
        raw_syscall(
            crate::FUTEX_WAIT,
            word as *const AtomicU32 as u64,
            expected as u64,
            timeout_ms,
            0,
        )
    })
    .map(|_| ())
}

pub fn futex_wake(word: &AtomicU32, count: u64) -> Result<usize> {
    result(unsafe {
        raw_syscall(
            crate::FUTEX_WAKE,
            word as *const AtomicU32 as u64,
            count,
            0,
            0,
        )
    })
}

pub struct Mutex<T> {
    locked: AtomicU32,
    value: UnsafeCell<T>,
}

// The atomic lock is the only access path to the contained value.
unsafe impl<T: Send> Sync for Mutex<T> {}

impl<T> Mutex<T> {
    pub const fn new(value: T) -> Self {
        Self {
            locked: AtomicU32::new(0),
            value: UnsafeCell::new(value),
        }
    }

    pub fn lock(&self) -> Result<MutexGuard<'_, T>> {
        loop {
            if self
                .locked
                .compare_exchange(0, 1, Ordering::Acquire, Ordering::Relaxed)
                .is_ok()
            {
                return Ok(MutexGuard {
                    mutex: self,
                    value: PhantomData,
                });
            }
            match futex_wait(&self.locked, 1, 0) {
                Ok(()) | Err(crate::WOULD_BLOCK) => {}
                Err(error) => return Err(error),
            }
        }
    }
}

pub struct MutexGuard<'a, T> {
    mutex: &'a Mutex<T>,
    value: PhantomData<&'a mut T>,
}

impl<T> Deref for MutexGuard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        unsafe { &*self.mutex.value.get() }
    }
}

impl<T> DerefMut for MutexGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        unsafe { &mut *self.mutex.value.get() }
    }
}

impl<T> Drop for MutexGuard<'_, T> {
    fn drop(&mut self) {
        self.mutex.locked.store(0, Ordering::Release);
        if let Err(error) = futex_wake(&self.mutex.locked, 32) {
            crate::fail("mutex wake", error);
        }
    }
}
