//! Runtime operations for Ghostty's explicitly selected native TinyIo.
use std::collections::BTreeMap;
use std::sync::{
    atomic::{AtomicU32, Ordering},
    Arc, Condvar, Mutex, Weak,
};

#[derive(Default)]
struct Waiter {
    lock: Mutex<()>,
    changed: Condvar,
}
static WAITERS: Mutex<BTreeMap<usize, Weak<Waiter>>> = Mutex::new(BTreeMap::new());

#[unsafe(no_mangle)]
pub extern "C" fn herdr_minik_monotonic_ms() -> u64 {
    crate::minik::observation::monotonic_ms().expect("native Ghostty clock failed")
}
#[unsafe(no_mangle)]
pub extern "C" fn herdr_minik_realtime_seconds() -> u64 {
    crate::minik::native::call(minik_abi::UNIX_TIME, 0, 0, 0)
        .expect("native Ghostty realtime clock failed") as u64
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn herdr_minik_futex_wait(
    pointer: *const u32,
    expected: u32,
    timeout_ns: u64,
) {
    assert!(
        !pointer.is_null() && pointer.is_aligned(),
        "invalid native Ghostty futex"
    );
    let value = unsafe { AtomicU32::from_ptr(pointer.cast_mut()) };
    let waiter = {
        let mut waiters = WAITERS
            .lock()
            .expect("native Ghostty waiter table poisoned");
        waiters.retain(|_, waiter| waiter.strong_count() != 0);
        match waiters.get(&(pointer as usize)).and_then(Weak::upgrade) {
            Some(waiter) => waiter,
            None => {
                let waiter = Arc::new(Waiter::default());
                waiters.insert(pointer as usize, Arc::downgrade(&waiter));
                waiter
            }
        }
    };
    let guard = waiter.lock.lock().expect("native Ghostty waiter poisoned");
    if value.load(Ordering::Acquire) != expected {
        return;
    }
    if timeout_ns == u64::MAX {
        drop(
            waiter
                .changed
                .wait(guard)
                .expect("native Ghostty wait failed"),
        );
    } else {
        drop(
            waiter
                .changed
                .wait_timeout(guard, std::time::Duration::from_nanos(timeout_ns))
                .expect("native Ghostty timed wait failed"),
        );
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn herdr_minik_futex_wake(pointer: *const u32, count: u32) {
    assert!(
        !pointer.is_null() && pointer.is_aligned(),
        "invalid native Ghostty futex wake"
    );
    let mut waiters = WAITERS
        .lock()
        .expect("native Ghostty waiter table poisoned");
    let waiter = waiters.get(&(pointer as usize)).and_then(Weak::upgrade);
    waiters.retain(|_, waiter| waiter.strong_count() != 0);
    drop(waiters);
    if let Some(waiter) = waiter {
        let _guard = waiter.lock.lock().expect("native Ghostty waiter poisoned");
        if count == 1 {
            waiter.changed.notify_one();
        } else if count > 1 {
            waiter.changed.notify_all();
        }
    }
}
