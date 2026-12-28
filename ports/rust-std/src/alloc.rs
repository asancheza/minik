use crate::alloc::Layout;
use crate::sync::atomic::{AtomicU32, Ordering};
use crate::sys::pal::syscall;
use core::ptr;

#[repr(C)]
struct Header {
    base: *mut u8,
}

static LOCK: AtomicU32 = AtomicU32::new(0);
// The explicitly authorized C heap remains below the private process's total quota.
const PRIVATE_HEAP_PAGES: usize = 512;
static mut PRIVATE_HEAP_BASE: usize = 0;
static mut PRIVATE_HEAP_USED: usize = 0;
static mut PRIVATE_COMPACT: Option<bool> = None;

fn compact_layouts() -> Option<bool> {
    // Called under LOCK. Lowering VM_LIMIT must not change existing allocation layouts.
    unsafe {
        if let Some(compact) = PRIVATE_COMPACT {
            return Some(compact);
        }
        let limit = syscall(239, 0, 0, 0, 0);
        if limit < 0 {
            return None;
        }
        let compact = limit == 4096;
        PRIVATE_COMPACT = Some(compact);
        Some(compact)
    }
}

#[unsafe(no_mangle)]
static mut minik_alloc_errno: i32 = 0;

#[unsafe(no_mangle)]
extern "C" fn minik_alloc_page_limit() -> usize {
    match unsafe { syscall(239, 0, 0, 0, 0) } {
        4096 => PRIVATE_HEAP_PAGES,
        limit if limit >= 0 => 384,
        _ => 0,
    }
}

#[unsafe(no_mangle)]
extern "C" fn minik_alloc_pages(pages: usize) -> *mut u8 {
    if pages == 0 {
        return ptr::null_mut();
    }
    let limit = unsafe { syscall(239, 0, 0, 0, 0) };
    if limit < 0 {
        return ptr::null_mut();
    }
    if limit == 4096 {
        return private_pages(pages);
    }
    // ALLOC_PAGES admits at most 64 pages per call; larger contiguous blocks
    // use the real VM reservation ABI without increasing the process quota.
    let result = if pages <= 64 {
        unsafe { syscall(11, pages as u64, 0, 0, 0) }
    } else {
        unsafe { syscall(235, pages as u64, 3, 0, 0) }
    };
    if result < 0 {
        ptr::null_mut()
    } else {
        ptr::with_exposed_provenance_mut(result as usize)
    }
}

fn private_pages(pages: usize) -> *mut u8 {
    // Called under LOCK; a reservation is not an up-front physical commitment.
    let used = unsafe { PRIVATE_HEAP_USED };
    let Some(end) = used.checked_add(pages).filter(|end| *end <= PRIVATE_HEAP_PAGES)
    else {
        return ptr::null_mut();
    };
    let mut base = unsafe { PRIVATE_HEAP_BASE };
    if base == 0 {
        let result = unsafe { syscall(235, PRIVATE_HEAP_PAGES as u64, 3, 0, 0) };
        if result < 0 {
            return ptr::null_mut();
        }
        base = result as usize;
        unsafe { PRIVATE_HEAP_BASE = base };
    }
    unsafe { PRIVATE_HEAP_USED = end };
    ptr::with_exposed_provenance_mut(base + used * 4096)
}

#[unsafe(no_mangle)]
extern "C" fn minik_alloc_extend_tail(end: *mut u8, pages: usize) -> *mut u8 {
    let limit = unsafe { syscall(239, 0, 0, 0, 0) };
    let base = unsafe { PRIVATE_HEAP_BASE };
    let used = unsafe { PRIVATE_HEAP_USED };
    if limit != 4096 || base == 0 || pages == 0 || end as usize != base + used * 4096 {
        return ptr::null_mut();
    }
    private_pages(pages)
}

unsafe extern "C" {
    fn minik_alloc_malloc(size: usize) -> *mut u8;
    fn minik_alloc_free(pointer: *mut u8);
    fn minik_alloc_realloc(pointer: *mut u8, size: usize) -> *mut u8;
    fn minik_alloc_heap_pages() -> usize;
    fn minik_alloc_heap_live_bytes() -> usize;
    fn minik_alloc_heap_peak_bytes() -> usize;
}

#[unsafe(no_mangle)]
unsafe extern "C" fn minik_alloc_heap_snapshot(out: *mut usize) {
    lock();
    unsafe {
        out.write(minik_alloc_heap_pages());
        out.add(1).write(minik_alloc_heap_live_bytes());
        out.add(2).write(minik_alloc_heap_peak_bytes());
    }
    unlock();
}

#[unsafe(no_mangle)]
extern "C" fn minik_alloc_report_failure(size: usize, alignment: usize) -> ! {
    use core::fmt::Write;
    struct Message {
        bytes: [u8; 256],
        len: usize,
    }
    impl core::fmt::Write for Message {
        fn write_str(&mut self, text: &str) -> core::fmt::Result {
            let end = self.len.checked_add(text.len()).ok_or(core::fmt::Error)?;
            self.bytes.get_mut(self.len..end).ok_or(core::fmt::Error)?.copy_from_slice(text.as_bytes());
            self.len = end;
            Ok(())
        }
    }
    let mut heap = [0; 3];
    unsafe { minik_alloc_heap_snapshot(heap.as_mut_ptr()) };
    let mut message = Message { bytes: [0; 256], len: 0 };
    let formatted = writeln!(
        message,
        "memory allocation of {size} bytes (aligned to {alignment} bytes) failed; native heap pages={} live={} peak={}",
        heap[0], heap[1], heap[2],
    );
    let bytes = if formatted.is_ok() {
        &message.bytes[..message.len]
    } else {
        b"Minik allocation failure: diagnostic buffer overflow\n"
    };
    // OOM reporting must not initialize stdio, allocate an error string, or run cleanup.
    fn write_fd(fd: u64, bytes: &[u8]) -> bool {
        let mut sent = 0;
        while sent < bytes.len() {
            let count = unsafe {
                syscall(28, fd, bytes[sent..].as_ptr() as u64, (bytes.len() - sent) as u64, 0)
            };
            if count <= 0 || count as usize > bytes.len() - sent {
                return false;
            }
            sent += count as usize;
        }
        true
    }
    if !write_fd(2, bytes) {
        let error = b"Minik allocation failure: stderr write failed\n";
        if !write_fd(1, error) || !write_fd(1, bytes) {
            unsafe { syscall(2, error.as_ptr() as u64, error.len() as u64, 0, 0) };
        }
    }
    unsafe { syscall(3, 127, 0, 0, 0) };
    core::intrinsics::abort_immediate()
}

fn lock() {
    while LOCK
        .compare_exchange(0, 1, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        let result = unsafe { syscall(53, LOCK.as_ptr() as u64, 1, 0, 0) };
        if result != 0 && result != -11 && result != -275 {
            crate::sys::pal::abort_internal();
        }
    }
}

fn unlock() {
    LOCK.store(0, Ordering::Release);
    let result = unsafe { syscall(54, LOCK.as_ptr() as u64, 32, 0, 0) };
    if result < 0 {
        crate::sys::pal::abort_internal();
    }
}

pub unsafe fn alloc(layout: Layout) -> *mut u8 {
    let align = layout.align().max(core::mem::align_of::<Header>());
    let Some(bytes) = layout
        .size()
        .checked_add(align - 1)
        .and_then(|n| n.checked_add(size_of::<Header>()))
    else {
        return ptr::null_mut();
    };
    lock();
    let Some(compact) = compact_layouts() else {
        unlock();
        return ptr::null_mut();
    };
    let compact = compact && layout.align() <= 16;
    let base = unsafe { minik_alloc_malloc(if compact { layout.size() } else { bytes }) };
    unlock();
    if base.is_null() || compact {
        return base;
    }
    let address = (base as usize + size_of::<Header>() + align - 1) & !(align - 1);
    let out = ptr::with_exposed_provenance_mut::<u8>(address);
    unsafe {
        out.sub(size_of::<Header>())
            .cast::<Header>()
            .write(Header { base })
    };
    out
}

pub unsafe fn alloc_zeroed(layout: Layout) -> *mut u8 {
    let out = unsafe { alloc(layout) };
    if !out.is_null() {
        unsafe { ptr::write_bytes(out, 0, layout.size()) };
    }
    out
}

pub unsafe fn dealloc(out: *mut u8, layout: Layout) {
    lock();
    let compact = compact_layouts().unwrap_or_else(|| crate::sys::pal::abort_internal());
    let base = if compact && layout.align() <= 16 {
        out
    } else {
        unsafe { out.sub(size_of::<Header>()).cast::<Header>().read().base }
    };
    unsafe { minik_alloc_free(base) };
    unlock();
}

pub unsafe fn realloc(out: *mut u8, layout: Layout, size: usize) -> *mut u8 {
    let align = layout.align().max(core::mem::align_of::<Header>());
    let Some(bytes) = size
        .checked_add(align - 1)
        .and_then(|n| n.checked_add(size_of::<Header>()))
    else {
        return ptr::null_mut();
    };
    lock();
    let Some(compact) = compact_layouts() else {
        unlock();
        return ptr::null_mut();
    };
    if compact && layout.align() <= 16 {
        let resized = unsafe { minik_alloc_realloc(out, size) };
        unlock();
        return resized;
    }
    let header = unsafe { out.sub(size_of::<Header>()).cast::<Header>().read() };
    let offset = out as usize - header.base as usize;
    let base = unsafe { minik_alloc_realloc(header.base, bytes) };
    unlock();
    if base.is_null() {
        return ptr::null_mut();
    }
    let address = (base as usize + size_of::<Header>() + align - 1) & !(align - 1);
    let resized = ptr::with_exposed_provenance_mut::<u8>(address);
    // A moved C allocation can change the alignment padding; its copied payload is at the old offset.
    unsafe {
        ptr::copy(base.add(offset), resized, layout.size().min(size));
        resized
            .sub(size_of::<Header>())
            .cast::<Header>()
            .write(Header { base });
    }
    resized
}
