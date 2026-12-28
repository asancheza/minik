//! Bounded dlmalloc arena backed by the existing owned-page API.
use core::{alloc::{GlobalAlloc,Layout},cell::UnsafeCell,sync::atomic::{AtomicBool,AtomicUsize,Ordering}};
use minik_user as os;

static PAGES: AtomicUsize = AtomicUsize::new(0);
static MAX_PAGES: AtomicUsize = AtomicUsize::new(256);
struct System;
unsafe impl dlmalloc::Allocator for System {
    fn alloc(&self, size: usize) -> (*mut u8,usize,u32) {
        let Some(size) = size.checked_add(4095).map(|n| n/4096*4096) else {
            return (core::ptr::null_mut(),0,0);
        };
        let pages = size/4096;
        let old = PAGES.fetch_add(pages,Ordering::Relaxed);
        if old.checked_add(pages).is_none_or(|n| n > MAX_PAGES.load(Ordering::Relaxed)) {
            PAGES.fetch_sub(pages,Ordering::Relaxed);
            return (core::ptr::null_mut(),0,0);
        }
        match os::memory::reserve(pages,os::VM_READ|os::VM_WRITE) {
            Ok(address) => (address as *mut u8,size,0),
            Err(error) => {
                PAGES.fetch_sub(pages,Ordering::Relaxed);
                os::eprintln!("preview: reserve: {} ({})",os::error_message(error),error);
                (core::ptr::null_mut(),0,0)
            }
        }
    }
    fn remap(&self,_ptr:*mut u8,_old:usize,_new:usize,_move:bool)->*mut u8 { core::ptr::null_mut() }
    fn free_part(&self,_ptr:*mut u8,_old:usize,_new:usize)->bool { false }
    fn free(&self,ptr:*mut u8,size:usize)->bool {
        match os::memory::unmap(ptr as u64,size/4096) {
            Ok(()) => { PAGES.fetch_sub(size/4096,Ordering::Relaxed); true }
            Err(error) => {
                os::eprintln!("preview: unmap: {} ({})",os::error_message(error),error); false
            }
        }
    }
    fn can_release_part(&self,_flags:u32)->bool { false }
    fn allocates_zeros(&self)->bool { true }
    fn page_size(&self)->usize { 4096 }
}
struct Heap {
    locked: AtomicBool,
    allocator: UnsafeCell<dlmalloc::Dlmalloc<System>>,
}
unsafe impl Sync for Heap {}
impl Heap {
    fn with<T>(&self,action:impl FnOnce(&mut dlmalloc::Dlmalloc<System>)->T)->T {
        while self.locked.compare_exchange_weak(false,true,Ordering::Acquire,Ordering::Relaxed).is_err() {
            core::hint::spin_loop();
        }
        let result = action(unsafe { &mut *self.allocator.get() });
        self.locked.store(false,Ordering::Release);
        result
    }
}
unsafe impl GlobalAlloc for Heap {
    unsafe fn alloc(&self,layout:Layout)->*mut u8 {
        self.with(|heap| heap.malloc(layout.size(),layout.align()))
    }
    unsafe fn dealloc(&self,ptr:*mut u8,layout:Layout) {
        self.with(|heap| heap.free(ptr,layout.size(),layout.align()));
    }
}
#[global_allocator]
static HEAP: Heap = Heap { locked:AtomicBool::new(false),
    allocator:UnsafeCell::new(dlmalloc::Dlmalloc::new_with_allocator(System)) };

pub fn desktop_profile() -> os::Result<()> {
    os::memory::limit(2048)?;
    MAX_PAGES.store(1024,Ordering::Relaxed);
    Ok(())
}
pub fn pages() -> usize { PAGES.load(Ordering::Relaxed) }
