//! Gate-protected, pinned syscall storage. No suspended CPU stack is retained.
use core::{
    future::Future,
    mem::{align_of, size_of, MaybeUninit},
    pin::Pin,
    task::{Context, Poll, Waker},
};

const CAPACITY: usize = 32;
const BYTES: usize = 64 * 1024;
type Result = core::result::Result<i64, i64>;
type Poller = unsafe fn(*mut u8, &mut Context<'_>) -> Poll<Result>;

#[repr(C, align(16))]
struct Slot {
    bytes: [MaybeUninit<u8>; BYTES],
    poll: Option<Poller>,
    drop: Option<unsafe fn(*mut u8)>,
    wait: Option<usize>,
    generations: [u64; 2],
}

impl Slot {
    const EMPTY: Self = Self {
        bytes: [MaybeUninit::uninit(); BYTES],
        poll: None,
        drop: None,
        wait: None,
        generations: [0; 2],
    };
}

static mut SLOTS: [Slot; CAPACITY] = [const { Slot::EMPTY }; CAPACITY];
static mut STEPS: [u8; crate::smp::MAX_CPUS] = [0; crate::smp::MAX_CPUS];
static mut WAIT: [Option<(usize, u64)>; crate::smp::MAX_CPUS] = [None; crate::smp::MAX_CPUS];

pub fn install<F: Future<Output = Result> + 'static>(index: usize, future: F) {
    assert!(size_of::<F>() <= BYTES, "syscall job exceeds fixed storage");
    assert!(align_of::<F>() <= align_of::<Slot>());
    unsafe {
        let slot = core::ptr::addr_of_mut!(SLOTS[index]);
        assert!((*slot).poll.is_none(), "reused live syscall job");
        core::ptr::addr_of_mut!((*slot).bytes)
            .cast::<F>()
            .write(future);
        (*slot).poll = Some(|p, cx| Pin::new_unchecked(&mut *p.cast::<F>()).poll(cx));
        (*slot).drop = Some(|p| p.cast::<F>().drop_in_place());
    }
}

pub fn poll(index: usize) -> Poll<Result> {
    unsafe {
        STEPS[crate::smp::cpu()] = 8;
        WAIT[crate::smp::cpu()] = None;
        let slot = core::ptr::addr_of_mut!(SLOTS[index]);
        (*slot).generations = core::array::from_fn(crate::irq::generation);
        (*slot).wait = None;
        let storage = core::ptr::addr_of_mut!((*slot).bytes).cast::<u8>();
        let mut cx = Context::from_waker(Waker::noop());
        let result = (*slot).poll.expect("missing syscall job")(storage, &mut cx);
        (*slot).wait = WAIT[crate::smp::cpu()].map(|(device, _)| device);
        if result.is_ready() {
            (*slot).drop.expect("missing syscall destructor")(storage);
            (*slot).drop = None;
            (*slot).poll = None;
        }

        result
    }
}

pub fn changed(index: usize) -> bool {
    unsafe {
        let slot = core::ptr::addr_of!(SLOTS[index]);
        (*slot)
            .wait
            .is_some_and(|device| crate::irq::generation(device) != (*slot).generations[device])
    }
}

pub fn retry_ms() -> u64 {
    unsafe { WAIT[crate::smp::cpu()].map_or(1, |(_, delay)| delay) }
}

pub async fn device_wait(device: usize, delay_ms: u64) {
    assert!(device < 2 && (1..=10).contains(&delay_ms));
    if crate::irq::enabled() {
        unsafe { WAIT[crate::smp::cpu()] = Some((device, delay_ms)) };
    }
    cooperate().await;
}

pub async fn bounded_step() {
    core::future::poll_fn(|_| unsafe {
        let remaining = &mut STEPS[crate::smp::cpu()];
        if *remaining == 0 {
            Poll::Pending
        } else {
            *remaining -= 1;
            Poll::Ready(())
        }
    })
    .await
}

pub async fn cooperate() {
    struct Yield(bool);
    impl Future for Yield {
        type Output = ();
        fn poll(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<()> {
            if self.0 {
                Poll::Ready(())
            } else {
                self.0 = true;
                Poll::Pending
            }
        }
    }
    Yield(false).await
}

/// Bootstrap only, before APs/tasks start. Runtime uses the scheduler instead.
pub fn boot<F: Future>(future: F) -> F::Output {
    let mut future = core::pin::pin!(future);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        unsafe { STEPS[crate::smp::cpu()] = 8 };
        if let Poll::Ready(value) = future.as_mut().poll(&mut cx) {
            return value;
        }
        core::hint::spin_loop();
    }
}

/// Reentrant ownership is by stable task ID, never by CPU or task-slot index.
pub struct Mutex {
    owner: u64,
    depth: usize,
    next: u64,
    serving: u64,
}

impl Mutex {
    pub const NEW: Self = Self {
        owner: 0,
        depth: 0,
        next: 0,
        serving: 0,
    };
}

pub struct Guard(*mut Mutex);

impl Guard {
    pub fn outermost(&self) -> bool {
        unsafe { (*self.0).depth == 1 }
    }
}

/// The mutex and its domain are accessed only while holding the kernel gate.
pub async unsafe fn acquire(mutex: *mut Mutex) -> Guard {
    let owner = crate::process::job_identity();
    if (*mutex).owner != owner {
        let ticket = (*mutex).next;
        (*mutex).next = ticket.checked_add(1).expect("I/O ticket overflow");
        loop {
            if (*mutex).serving == ticket {
                break;
            }
            crate::process::job_waiting_for((*mutex).owner);
            cooperate().await;
        }
        assert_eq!((*mutex).depth, 0);
        (*mutex).owner = owner;
    }
    crate::process::job_waiting_for(0);
    (*mutex).depth += 1;
    Guard(mutex)
}

impl Drop for Guard {
    fn drop(&mut self) {
        unsafe {
            let mutex = &mut *self.0;
            assert_eq!(mutex.owner, crate::process::job_identity());
            mutex.depth -= 1;
            if mutex.depth == 0 {
                mutex.owner = 0;
                mutex.serving += 1;
            }
        }
    }
}
