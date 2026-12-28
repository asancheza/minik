//! Ghostty's real allocator ABI, backed by System and owned native VM regions.
use std::alloc::{GlobalAlloc, Layout, System};
use std::ffi::c_void;
use std::ptr;

#[derive(Clone, Copy)]
#[repr(C)]
struct Header {
    base: *mut u8,
    size: usize,
    align: usize,
    capacity: usize,
    length: usize,
    pages: usize,
}

fn vm_call(number: u64, a: u64, b: u64) -> i64 {
    let result;
    unsafe {
        core::arch::asm!(
            "int 0x80",
            inlateout("rax") number as i64 => result,
            in("rdi") a, in("rsi") b, in("rdx") 0u64, in("r10") 0u64,
            options(nostack),
        );
    }
    result
}

unsafe extern "C" fn allocate(
    _: *mut c_void,
    length: usize,
    alignment: u8,
    _: usize,
) -> *mut c_void {
    let Some(align) = 1usize.checked_shl(u32::from(alignment)) else {
        return ptr::null_mut();
    };
    let Some(size) = length
        .checked_add(size_of::<Header>())
        .and_then(|size| size.checked_add(align - 1))
    else {
        return ptr::null_mut();
    };
    if length == 0 {
        return ptr::null_mut();
    }
    let Ok(layout) = Layout::from_size_align(size, align.max(align_of::<Header>())) else {
        return ptr::null_mut();
    };
    // Keep std's bounded small-block heap unchanged. Large terminal allocations
    // own real VM regions and release them immediately, within the kernel quota.
    let pages = if size >= 64 * 1024 {
        size.div_ceil(4096)
    } else {
        0
    };
    let base = if pages == 0 {
        unsafe { System.alloc(layout) }
    } else {
        let address = vm_call(
            minik_abi::VM_RESERVE,
            pages as u64,
            minik_abi::VM_READ | minik_abi::VM_WRITE,
        );
        if address < 0 {
            eprintln!("native Ghostty VM allocation failed: bytes={length} error={address}");
            ptr::null_mut()
        } else {
            ptr::with_exposed_provenance_mut(address as usize)
        }
    };
    if base.is_null() {
        eprintln!("native Ghostty allocation failed: bytes={length} alignment={alignment}");
        return ptr::null_mut();
    }
    let offset =
        size_of::<Header>() + (align - (base.addr() + size_of::<Header>()) % align) % align;
    let memory = unsafe { base.add(offset) };
    unsafe {
        memory
            .sub(size_of::<Header>())
            .cast::<Header>()
            .write(Header {
                base,
                size,
                align: layout.align(),
                capacity: length,
                length,
                pages,
            });
    }
    memory.cast()
}

unsafe fn header(memory: *mut c_void, length: usize) -> Header {
    let header = unsafe {
        memory
            .cast::<u8>()
            .sub(size_of::<Header>())
            .cast::<Header>()
            .read()
    };
    assert_eq!(header.length, length, "Ghostty allocator length contract");
    header
}

unsafe extern "C" fn resize(
    _: *mut c_void,
    memory: *mut c_void,
    length: usize,
    _: u8,
    new_length: usize,
    _: usize,
) -> bool {
    let mut value = unsafe { header(memory, length) };
    if new_length == 0 || new_length > value.capacity {
        return false;
    }
    value.length = new_length;
    unsafe {
        memory
            .cast::<u8>()
            .sub(size_of::<Header>())
            .cast::<Header>()
            .write(value)
    };
    true
}

unsafe extern "C" fn free(_: *mut c_void, memory: *mut c_void, length: usize, _: u8, _: usize) {
    let value = unsafe { header(memory, length) };
    if value.pages == 0 {
        let layout =
            Layout::from_size_align(value.size, value.align).expect("Ghostty allocation layout");
        unsafe { System.dealloc(value.base, layout) };
    } else {
        let result = vm_call(minik_abi::VM_UNMAP, value.base as u64, value.pages as u64);
        assert_eq!(result, 0, "native Ghostty VM unmap failed");
    }
}

unsafe extern "C" fn remap(
    ctx: *mut c_void,
    memory: *mut c_void,
    length: usize,
    alignment: u8,
    new_length: usize,
    return_address: usize,
) -> *mut c_void {
    if unsafe { resize(ctx, memory, length, alignment, new_length, return_address) } {
        return memory;
    }
    let replacement = unsafe { allocate(ctx, new_length, alignment, return_address) };
    if !replacement.is_null() {
        unsafe {
            ptr::copy_nonoverlapping(
                memory.cast::<u8>(),
                replacement.cast::<u8>(),
                length.min(new_length),
            );
            free(ctx, memory, length, alignment, return_address);
        }
    }
    replacement
}

#[repr(C)]
struct Vtable {
    alloc: unsafe extern "C" fn(*mut c_void, usize, u8, usize) -> *mut c_void,
    resize: unsafe extern "C" fn(*mut c_void, *mut c_void, usize, u8, usize, usize) -> bool,
    remap: unsafe extern "C" fn(*mut c_void, *mut c_void, usize, u8, usize, usize) -> *mut c_void,
    free: unsafe extern "C" fn(*mut c_void, *mut c_void, usize, u8, usize),
}

#[repr(C)]
struct Allocator {
    ctx: *mut c_void,
    vtable: &'static Vtable,
}

// The context is never dereferenced; System serializes its native allocator.
unsafe impl Sync for Allocator {}
static VTABLE: Vtable = Vtable {
    alloc: allocate,
    resize,
    remap,
    free,
};
static ALLOCATOR: Allocator = Allocator {
    ctx: ptr::null_mut(),
    vtable: &VTABLE,
};

pub(super) fn get() -> *const c_void {
    (&raw const ALLOCATOR).cast()
}

#[cfg(feature = "allocator-probe")]
pub(super) fn verify_contract() {
    unsafe {
        assert!(allocate(ptr::null_mut(), 1, usize::BITS as u8, 0).is_null());
        for alignment in [0, 1, 3, 5, 12] {
            let ctx = ptr::null_mut();
            let memory = allocate(ctx, 64, alignment, 0);
            assert!(!memory.is_null());
            assert_eq!(memory.addr() % (1usize << alignment), 0);
            ptr::write_bytes(memory.cast::<u8>(), 0x5a, 64);
            assert!(resize(ctx, memory, 64, alignment, 32, 0));
            assert_eq!(remap(ctx, memory, 32, alignment, 64, 0), memory);
            assert!(!resize(ctx, memory, 64, alignment, 512, 0));
            assert!(remap(ctx, memory, 64, alignment, usize::MAX, 0).is_null());
            assert_eq!(
                std::slice::from_raw_parts(memory.cast::<u8>(), 64),
                &[0x5a; 64]
            );
            let replacement = remap(ctx, memory, 64, alignment, 512, 0);
            assert!(!replacement.is_null());
            assert_eq!(
                std::slice::from_raw_parts(replacement.cast::<u8>(), 64),
                &[0x5a; 64]
            );
            free(ctx, replacement, 512, alignment, 0);
        }
        assert!(!get().is_null());
        let memory = allocate(ptr::null_mut(), 128 * 1024, 12, 0);
        assert!(!memory.is_null());
        ptr::write_bytes(memory.cast::<u8>(), 0x31, 128 * 1024);
        assert_eq!(*memory.cast::<u8>().add(128 * 1024 - 1), 0x31);
        free(ptr::null_mut(), memory, 128 * 1024, 12, 0);
    }
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
    let workers: Vec<_> = (0..2)
        .map(|pattern| {
            let barrier = barrier.clone();
            std::thread::Builder::new()
                .stack_size(64 * 1024)
                .spawn(move || unsafe {
                    let memory = allocate(ptr::null_mut(), 128 * 1024, 12, 0);
                    assert!(!memory.is_null());
                    ptr::write_bytes(memory.cast::<u8>(), pattern, 128 * 1024);
                    barrier.wait();
                    assert!(
                        std::slice::from_raw_parts(memory.cast::<u8>(), 128 * 1024)
                            .iter()
                            .all(|byte| *byte == pattern)
                    );
                    free(ptr::null_mut(), memory, 128 * 1024, 12, 0);
                })
                .unwrap()
        })
        .collect();
    for worker in workers {
        worker.join().unwrap();
    }
}
