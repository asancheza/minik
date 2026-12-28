use crate::sync::atomic::{AtomicPtr, AtomicU64, AtomicUsize, Ordering};
use crate::sys::pal::syscall;
use core::ptr;

pub type Key = usize;
const KEYS: usize = 128;
const THREADS: usize = 32;
static DTORS: [AtomicUsize; KEYS] = [const { AtomicUsize::new(0) }; KEYS];
static IDS: [AtomicU64; THREADS] = [const { AtomicU64::new(0) }; THREADS];
static VALUES: [[AtomicPtr<u8>; KEYS]; THREADS] =
    [const { [const { AtomicPtr::new(ptr::null_mut()) }; KEYS] }; THREADS];

fn slot() -> usize {
    let tid = unsafe { syscall(52, 0, 0, 0, 0) };
    rtassert!(tid > 0);
    for (index, id) in IDS.iter().enumerate() {
        if id.load(Ordering::Acquire) == tid as u64 {
            return index;
        }
    }
    for (index, id) in IDS.iter().enumerate() {
        if id
            .compare_exchange(0, tid as u64, Ordering::AcqRel, Ordering::Relaxed)
            .is_ok()
        {
            return index;
        }
    }
    rtabort!("Minik TLS task capacity exhausted");
}

fn index(key: Key) -> usize {
    rtassert!(key > 0 && key <= KEYS);
    key - 1
}

pub fn create(dtor: Option<unsafe extern "C" fn(*mut u8)>) -> Key {
    let value = dtor.map_or(1, |dtor| dtor as *const () as usize);
    for (index, entry) in DTORS.iter().enumerate() {
        if entry
            .compare_exchange(0, value, Ordering::AcqRel, Ordering::Relaxed)
            .is_ok()
        {
            return index + 1;
        }
    }
    rtabort!("Minik TLS key capacity exhausted");
}

pub unsafe fn destroy(key: Key) {
    let index = index(key);
    for values in &VALUES {
        values[index].store(ptr::null_mut(), Ordering::Release);
    }
    DTORS[index].store(0, Ordering::Release);
}

pub unsafe fn get(key: Key) -> *mut u8 {
    VALUES[slot()][index(key)].load(Ordering::Acquire)
}

pub unsafe fn set(key: Key, value: *mut u8) {
    VALUES[slot()][index(key)].store(value, Ordering::Release);
}

pub unsafe fn run_dtors() {
    let slot = slot();
    // As with pthread keys, a destructor may reinitialize another key.
    for _ in 0..4 {
        let mut called = false;
        for (index, dtor) in DTORS.iter().enumerate() {
            let dtor = dtor.load(Ordering::Acquire);
            if dtor > 1 {
                let value = VALUES[slot][index].swap(ptr::null_mut(), Ordering::AcqRel);
                if !value.is_null() {
                    called = true;
                    let dtor: unsafe extern "C" fn(*mut u8) = unsafe { core::mem::transmute(dtor) };
                    unsafe { dtor(value) };
                }
            }
        }
        if !called {
            break;
        }
    }
    crate::rt::thread_cleanup();
    for value in &VALUES[slot] {
        value.store(ptr::null_mut(), Ordering::Release);
    }
    IDS[slot].store(0, Ordering::Release);
}
