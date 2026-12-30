use super::check;
use core::{
    cell::UnsafeCell,
    sync::atomic::{AtomicU32, AtomicU64, Ordering},
};
use minik_user::{
    self as os,
    request::{Control, WorkerPermit},
    thread::Thread,
};

struct Job<'a> {
    permit: UnsafeCell<Option<WorkerPermit<'a>>>,
    duplicate: UnsafeCell<Option<WorkerPermit<'a>>>,
    ready: AtomicU32,
    release: AtomicU32,
    tid: AtomicU64,
    bytes: usize,
    cancelled_attach: bool,
}
impl<'a> Job<'a> {
    fn new(permit: WorkerPermit<'a>, duplicate: Option<WorkerPermit<'a>>, bytes: usize) -> Self {
        Self {
            permit: UnsafeCell::new(Some(permit)),
            duplicate: UnsafeCell::new(duplicate),
            ready: AtomicU32::new(0),
            release: AtomicU32::new(0),
            tid: AtomicU64::new(0),
            bytes,
            cancelled_attach: false,
        }
    }
}
fn get<T>(value: os::Result<T>) -> T {
    os::require(value, "probe: request workers")
}
fn wait(word: &AtomicU32) {
    let deadline = get(os::monotonic_ms()).saturating_add(4000);
    while word.load(Ordering::Acquire) == 0 {
        check(
            get(os::monotonic_ms()) < deadline,
            "request worker bounded wait",
        );
        get(os::thread::sleep_ms(1));
    }
}
extern "C" fn worker(argument: usize) -> i64 {
    // The owner retains both stack jobs and their borrowing scope through join.
    let job = unsafe { &*(argument as *const Job<'_>) };
    job.tid.store(os::thread::id(), Ordering::Release);
    let permit = unsafe { (&mut *job.permit.get()).take() }.expect("single worker admission");
    if job.cancelled_attach {
        check(
            matches!(permit.attach(), Err(os::UNAVAILABLE)),
            "cancelled native attach",
        );
        check(
            os::request::check() == Ok(()),
            "failed attach leaves task unscoped",
        );
        return 37;
    }
    let attached = get(permit.attach());
    if let Some(duplicate) = unsafe { (&mut *job.duplicate.get()).take() } {
        check(
            matches!(duplicate.attach(), Err(os::WOULD_BLOCK)),
            "duplicate native TID rejected",
        );
    }
    let mut ran = false;
    check(
        os::request::cpu_only(|| ran = true) == Err(os::WOULD_BLOCK) && !ran,
        "admitted native worker cannot enter CPU exemption",
    );
    get(os::request::check_work());
    check(
        get(os::request::timeout(10000)) <= 5000,
        "native worker inherits owner deadline",
    );
    get(os::request::stage(1, "native.request.worker"));
    os::request::received(job.bytes);
    job.ready.store(1, Ordering::Release);
    wait(&job.release);
    check(
        os::request::check() == Err(os::UNAVAILABLE),
        "native cancellation reaches worker",
    );
    drop(attached);
    check(
        os::request::check() == Ok(()),
        "native retirement clears TID admission",
    );
    job.ready.store(2, Ordering::Release);
    37
}
extern "C" fn unattached(_: usize) -> i64 {
    check(
        os::request::check() == Ok(()),
        "unattached native task does not inherit cancellation",
    );
    37
}
fn session(duplicate: bool) {
    let control = Control::new();
    let scope = get(control.enter(5000));
    check(
        matches!(scope.worker().unwrap().attach(), Err(os::WOULD_BLOCK)),
        "owner cannot attach as its own worker",
    );
    get(os::request::cpu_only(|| {
        check(
            matches!(scope.worker(), Err(os::WOULD_BLOCK)),
            "CPU-only owner cannot reserve a native worker",
        );
    }));
    let first = get(scope.worker());
    let second = get(scope.worker());
    check(
        matches!(scope.worker(), Err(os::WOULD_BLOCK)),
        "native two-permit limit",
    );
    let mut ran = false;
    check(
        os::request::cpu_only(|| ran = true) == Err(os::WOULD_BLOCK) && !ran,
        "reserved permits exclude owner CPU exemption",
    );
    let (first, second) = if duplicate {
        (Job::new(first, Some(second), 10), None)
    } else {
        (Job::new(first, None, 10), Some(Job::new(second, None, 20)))
    };
    let first_thread = get(Thread::spawn(worker, &first as *const Job<'_> as usize));
    let first_tid = first_thread.id();
    let second_thread = second
        .as_ref()
        .map(|job| get(Thread::spawn(worker, job as *const Job<'_> as usize)));
    wait(&first.ready);
    if let Some(job) = &second {
        wait(&job.ready);
        check(
            job.tid.load(Ordering::Acquire) != first_tid,
            "distinct native worker TIDs",
        );
    }
    check(
        first.tid.load(Ordering::Acquire) == first_tid && first_tid != os::thread::id(),
        "permit attached to the spawned native task",
    );
    let progress = control.progress(get(os::monotonic_ms()));
    check(
        (progress.resources, progress.bytes) == if duplicate { (1, 10) } else { (2, 30) },
        "native worker progress reaches the owning control",
    );
    control.cancel();
    check(
        os::request::check() == Err(os::UNAVAILABLE),
        "native owner remains scoped",
    );
    check(
        get(get(Thread::spawn(unattached, 0)).join()) == 37,
        "ordinary native task isolation",
    );
    first.release.store(1, Ordering::Release);
    if let Some(job) = &second {
        job.release.store(1, Ordering::Release);
    }
    check(
        get(first_thread.join()) == 37,
        "native owner joins first worker",
    );
    if let Some(thread) = second_thread {
        check(get(thread.join()) == 37, "native owner joins second worker");
    }
    check(
        first.ready.load(Ordering::Acquire) == 2,
        "native worker retired before join",
    );
    drop(second);
    drop(first);
    drop(scope);
    check(
        os::request::check() == Ok(()),
        "native owner scope released after all joins",
    );
}
pub fn run() -> i32 {
    session(false);
    session(true);
    let control = Control::new();
    let scope = get(control.enter(5000));
    let mut late = Job::new(get(scope.worker()), None, 0);
    late.cancelled_attach = true;
    let unused = get(scope.worker());
    drop(unused);
    control.cancel();
    check(
        get(get(Thread::spawn(worker, &late as *const Job<'_> as usize)).join()) == 37,
        "cancelled native attach retires before owner scope",
    );
    drop(late);
    drop(scope);
    let next = Control::new();
    let scope = get(next.enter(5000));
    let a = get(scope.worker());
    let b = get(scope.worker());
    drop((a, b));
    check(
        get(os::request::cpu_only(|| 9)) == 9,
        "native permits reusable after cancellation",
    );
    drop(scope);
    os::println!(
        "request-workers: admission attach-tid cpu-only cancellation retirement owner-join PASS"
    );
    0
}
