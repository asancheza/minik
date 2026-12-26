use crate::*;
use core::sync::atomic::{AtomicUsize, Ordering};

// Spawn creates a fresh AddressSpace::EMPTY, never an inherited self quota.
static CURRENT_LIMIT: AtomicUsize = AtomicUsize::new(512);

pub(crate) fn current_limit() -> usize {
    CURRENT_LIMIT.load(Ordering::Acquire)
}

pub fn reserve(pages: usize, protection: u64) -> Result<u64> {
    result(unsafe { raw_syscall(VM_RESERVE, pages as u64, protection, 0, 0) })
        .map(|address| address as u64)
}

pub fn unmap(address: u64, pages: usize) -> Result<()> {
    result(unsafe { raw_syscall(VM_UNMAP, address, pages as u64, 0, 0) }).map(|_| ())
}

pub fn protect(address: u64, pages: usize, protection: u64) -> Result<()> {
    result(unsafe { raw_syscall(VM_PROTECT, address, pages as u64, protection, 0) }).map(|_| ())
}

pub fn limit(pages: usize) -> Result<()> {
    result(unsafe { raw_syscall(VM_LIMIT, pages as u64, 0, 0, 0) })?;
    CURRENT_LIMIT.store(pages, Ordering::Release);
    Ok(())
}
