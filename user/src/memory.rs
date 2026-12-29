use crate::*;
use core::sync::atomic::{AtomicUsize, Ordering};

// Spawn creates a fresh AddressSpace::EMPTY, never an inherited self quota.
static CURRENT_LIMIT: AtomicUsize = AtomicUsize::new(512);
static RESERVED_PAGES: AtomicUsize = AtomicUsize::new(0);

pub fn page_limit() -> Result<usize> {
    result(unsafe { raw_syscall(VM_GET_LIMIT, 0, 0, 0, 0) })
}

/// Successful VM reservations include pages that have not faulted into RAM yet.
pub fn reserved_pages() -> usize {
    RESERVED_PAGES.load(Ordering::Acquire)
}

/// Configured self quota; does not change or reserve it.
pub fn current_limit() -> usize {
    CURRENT_LIMIT.load(Ordering::Acquire)
}

pub fn reserve(pages: usize, protection: u64) -> Result<u64> {
    result(unsafe { raw_syscall(VM_RESERVE, pages as u64, protection, 0, 0) })
        .map(|address| {
            RESERVED_PAGES.fetch_add(pages, Ordering::AcqRel);
            address as u64
        })
}

pub fn unmap(address: u64, pages: usize) -> Result<()> {
    result(unsafe { raw_syscall(VM_UNMAP, address, pages as u64, 0, 0) })?;
    RESERVED_PAGES.fetch_update(Ordering::AcqRel, Ordering::Acquire, |reserved| {
        reserved.checked_sub(pages)
    }).map_err(|reserved| {
        eprintln!("VM reservation accounting mismatch: reserved={} unmapped={}", reserved, pages);
        INVALID
    })?;
    Ok(())
}

pub fn protect(address: u64, pages: usize, protection: u64) -> Result<()> {
    result(unsafe { raw_syscall(VM_PROTECT, address, pages as u64, protection, 0) }).map(|_| ())
}

pub fn limit(pages: usize) -> Result<()> {
    result(unsafe { raw_syscall(VM_LIMIT, pages as u64, 0, 0, 0) })?;
    CURRENT_LIMIT.store(pages, Ordering::Release);
    Ok(())
}
