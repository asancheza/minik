//! HOST tests of the real fixed-slot executor; hardware notifications are disabled.
#![allow(dead_code, static_mut_refs)]

use core::sync::atomic::{AtomicU64, AtomicUsize, Ordering::SeqCst};

mod smp {
    pub const MAX_CPUS: usize = 4;
    pub fn cpu() -> usize {
        0
    }
}

mod irq {
    pub fn enabled() -> bool {
        false
    }
    pub fn generation(_: usize) -> u64 {
        0
    }
}

static IDENTITY: AtomicU64 = AtomicU64::new(1);
static WAITING_FOR: AtomicU64 = AtomicU64::new(0);
mod process {
    pub fn job_identity() -> u64 {
        super::IDENTITY.load(super::SeqCst)
    }
    pub fn job_waiting_for(owner: u64) {
        super::WAITING_FOR.store(owner, super::SeqCst);
    }
}

#[path = "../kernel/src/jobs.rs"]
mod jobs;

static COMPLETED: AtomicUsize = AtomicUsize::new(0);
static DROPPED: AtomicUsize = AtomicUsize::new(0);
static mut MUTEX: jobs::Mutex = jobs::Mutex::NEW;

struct DropMarker;
impl Drop for DropMarker {
    fn drop(&mut self) {
        DROPPED.fetch_add(1, SeqCst);
    }
}

fn poll(index: usize, identity: u64) -> core::task::Poll<Result<i64, i64>> {
    IDENTITY.store(identity, SeqCst);
    jobs::poll(index)
}

#[test]
fn independent_slots_and_fifo_leases_keep_owned_storage_until_completion() {
    jobs::install(0, async {
        let _owned = DropMarker;
        jobs::cooperate().await;
        jobs::cooperate().await;
        Ok(11)
    });
    jobs::install(1, async {
        let _owned = DropMarker;
        jobs::cooperate().await;
        Ok(22)
    });
    assert!(poll(0, 1).is_pending());
    assert!(poll(1, 2).is_pending());
    assert_eq!(poll(1, 2), core::task::Poll::Ready(Ok(22)));
    assert_eq!(DROPPED.load(SeqCst), 1);
    assert!(poll(0, 1).is_pending());
    assert_eq!(poll(0, 1), core::task::Poll::Ready(Ok(11)));
    assert_eq!(DROPPED.load(SeqCst), 2);

    for index in 0..3 {
        jobs::install(index, async move {
            let _guard = unsafe { jobs::acquire(core::ptr::addr_of_mut!(MUTEX)).await };
            assert_eq!(COMPLETED.load(SeqCst), index);
            jobs::cooperate().await;
            COMPLETED.fetch_add(1, SeqCst);
            Ok(index as i64)
        });
    }
    assert!(poll(0, 10).is_pending());
    assert!(poll(1, 11).is_pending());
    assert_eq!(WAITING_FOR.load(SeqCst), 10);
    assert!(poll(2, 12).is_pending());
    assert_eq!(poll(0, 10), core::task::Poll::Ready(Ok(0)));
    assert!(poll(2, 12).is_pending());
    assert!(poll(1, 11).is_pending());
    assert_eq!(WAITING_FOR.load(SeqCst), 0);
    assert_eq!(poll(1, 11), core::task::Poll::Ready(Ok(1)));
    assert!(poll(2, 12).is_pending());
    assert_eq!(poll(2, 12), core::task::Poll::Ready(Ok(2)));
    assert_eq!(COMPLETED.load(SeqCst), 3);
}
