use crate::ffi::CStr;
use crate::io;
use crate::num::NonZeroUsize;
use crate::sys::pal::{checked, syscall};
use crate::thread::ThreadInit;
use crate::time::Duration;
use core::arch::global_asm;

pub const DEFAULT_MIN_STACK_SIZE: usize = 64 * 1024;

pub struct Thread {
    tid: u64,
}

unsafe impl Send for Thread {}
unsafe impl Sync for Thread {}

global_asm!(
    ".global minik_std_thread_return",
    "minik_std_thread_return:",
    "mov rdi, rax",
    "mov rax, 50",
    "int 0x80",
    "ud2",
);

unsafe extern "C" {
    fn minik_std_thread_return();
}

impl Thread {
    pub unsafe fn new(stack: usize, init: Box<ThreadInit>) -> io::Result<Thread> {
        if stack > DEFAULT_MIN_STACK_SIZE {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "Minik thread stack is 64 KiB",
            ));
        }
        extern "C" fn start(argument: usize) -> i64 {
            let init = unsafe {
                Box::from_raw(core::ptr::with_exposed_provenance_mut::<ThreadInit>(
                    argument,
                ))
            };
            init.init()();
            unsafe { crate::sys::thread_local::key::run_dtors() };
            0
        }
        let argument = Box::into_raw(init).expose_provenance();
        let result = unsafe {
            syscall(
                49,
                start as *const () as u64,
                argument as u64,
                minik_std_thread_return as *const () as u64,
                0,
            )
        };
        match checked(result) {
            Ok(tid) => Ok(Thread { tid: tid as u64 }),
            Err(error) => {
                unsafe {
                    drop(Box::from_raw(core::ptr::with_exposed_provenance_mut::<
                        ThreadInit,
                    >(argument)))
                };
                Err(error)
            }
        }
    }

    pub fn join(mut self) {
        let mut code = 0i64;
        let result = unsafe { syscall(51, self.tid, (&raw mut code) as u64, 0, 0) };
        rtassert!(result >= 0);
        self.tid = 0;
    }
}

impl Drop for Thread {
    fn drop(&mut self) {
        if self.tid != 0 {
            let result = unsafe { syscall(296, self.tid, 0, 0, 0) };
            rtassert!(result >= 0);
        }
    }
}

pub fn current_os_id() -> Option<u64> {
    let tid = unsafe { syscall(52, 0, 0, 0, 0) };
    rtassert!(tid > 0);
    Some(tid as u64)
}

pub fn available_parallelism() -> io::Result<NonZeroUsize> {
    // CPU_INFO's ABI record is deliberately not guessed here.
    Err(io::Error::UNKNOWN_THREAD_COUNT)
}

pub fn set_name(_: &CStr) {
    // Minik has no OS thread-name API; Rust retains the logical name itself.
}

pub fn yield_now() {
    let result = unsafe { syscall(6, 0, 0, 0, 0) };
    rtassert!(result >= 0);
}

pub fn sleep(duration: Duration) {
    let mut remaining = crate::sys::pal::milliseconds(duration);
    while remaining > 0 {
        let chunk = remaining.min(60_000);
        let result = unsafe { syscall(48, chunk, 0, 0, 0) };
        rtassert!(result >= 0);
        remaining -= chunk;
    }
}
