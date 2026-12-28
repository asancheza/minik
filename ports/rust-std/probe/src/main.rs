#![no_main]
// The TLS probe deliberately covers lazy as well as const initialization.
#![allow(clippy::missing_const_for_thread_local)]

#[path = "../../../herdr-native/native.rs"]
mod native;
#[path = "../../../herdr-native/pty.rs"]
mod pty;
mod pty_tests;
#[path = "../../../herdr-native/reactor.rs"]
mod reactor;
mod reactor_tests;
use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

std::thread_local! {
    static LOCAL: Cell<usize> = Cell::new(0);
    static DROP: Dropped = const { Dropped };
}

static DROPPED: AtomicUsize = AtomicUsize::new(0);

struct Dropped;
impl Drop for Dropped {
    fn drop(&mut self) {
        DROPPED.fetch_add(1, Ordering::SeqCst);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    if std::env::args().any(|arg| arg == "pty-exit") {
        pty_tests::exit_child();
    }
    if std::env::args().any(|arg| arg == "pty-idle") {
        pty_tests::idle();
    }
    if std::env::args().any(|arg| arg == "abort") {
        let _bytes = vec![19u8; 16384];
        panic!("MINIK_STD_ABORT_EXPECTED");
    }
    run();
    pty_tests::run();
    reactor_tests::run();
    std::process::exit(0)
}

fn run() {
    println!("MINIK_STD_START");
    assert_eq!(std::env::args().next().unwrap(), "probe");
    unsafe { std::env::set_var("STD_CHECK", "native value") };
    assert_eq!(std::env::var("STD_CHECK").unwrap(), "native value");
    assert!(std::env::vars().any(|(key, value)| key == "STD_CHECK" && value == "native value"));
    unsafe { std::env::remove_var("STD_CHECK") };
    assert!(std::env::var("STD_CHECK").is_err());
    unsafe { std::env::set_var("TERM_PROGRAM_VERSION", "") };
    assert_eq!(std::env::var("TERM_PROGRAM_VERSION").unwrap(), "");
    unsafe { std::env::set_var("HC_TERMINAL_SOCKET", "/tmp/hc-native.sock") };
    assert_eq!(
        std::env::var("HC_TERMINAL_SOCKET").unwrap(),
        "/tmp/hc-native.sock"
    );
    assert!(
        std::env::vars()
            .any(|(key, value)| key == "HC_TERMINAL_SOCKET" && value == "/tmp/hc-native.sock")
    );
    unsafe {
        std::env::remove_var("TERM_PROGRAM_VERSION");
        std::env::remove_var("HC_TERMINAL_SOCKET");
    }
    assert!(std::env::var("TERM_PROGRAM_VERSION").is_err());
    assert!(std::env::var("HC_TERMINAL_SOCKET").is_err());
    LOCAL.set(17);
    let shared = Arc::new((Mutex::new(0usize), Condvar::new()));
    let once = Arc::new(OnceLock::new());
    let clone = shared.clone();
    let once_clone = once.clone();
    let start = Instant::now();
    let worker = std::thread::Builder::new()
        .stack_size(64 * 1024)
        .spawn(move || {
            assert_eq!(LOCAL.get(), 0);
            LOCAL.set(23);
            DROP.with(|_| {});
            std::thread::sleep(Duration::from_millis(20));
            assert_eq!(*once_clone.get_or_init(|| 31), 31);
            let (mutex, wake) = &*clone;
            *mutex.lock().unwrap() = LOCAL.get();
            wake.notify_one();
            47
        })
        .unwrap();
    let (mutex, wake) = &*shared;
    let mut value = mutex.lock().unwrap();
    while *value == 0 {
        value = wake.wait(value).unwrap();
    }
    assert_eq!(*value, 23);
    drop(value);
    assert_eq!(worker.join().unwrap(), 47);
    assert_eq!(LOCAL.get(), 17);
    assert_eq!(DROPPED.load(Ordering::SeqCst), 1);
    assert_eq!(*once.get().unwrap(), 31);
    assert!(start.elapsed() >= Duration::from_millis(20));
    let (guard, timeout) = wake
        .wait_timeout(mutex.lock().unwrap(), Duration::from_millis(5))
        .unwrap();
    assert!(timeout.timed_out());
    drop(guard);
    let bytes = vec![7u8; 8192];
    assert_eq!(bytes.iter().map(|x| *x as usize).sum::<usize>(), 57344);
    drop(bytes);
    let layout = std::alloc::Layout::from_size_align(4096, 16384).unwrap();
    unsafe {
        let pointer = std::alloc::alloc_zeroed(layout);
        assert!(!pointer.is_null() && pointer as usize % 16384 == 0);
        assert!(
            std::slice::from_raw_parts(pointer, 4096)
                .iter()
                .all(|byte| *byte == 0)
        );
        std::alloc::dealloc(pointer, layout);
        let oversized = std::alloc::Layout::from_size_align(4 * 1024 * 1024, 16).unwrap();
        // Global allocation calls may be elided; exercise the actual System backend.
        let failed =
            std::alloc::GlobalAlloc::alloc(&std::alloc::System, std::hint::black_box(oversized));
        assert!(std::hint::black_box(failed).is_null());
    }
    for _ in 0..1024 {
        drop(vec![3u8; 32]);
    }
    let large = vec![11u8; 300 * 1024];
    assert!(large.iter().all(|byte| *byte == 11));
    drop(large);
    for _ in 0..40 {
        std::thread::spawn(|| {
            DROP.with(|_| {});
        })
        .join()
        .unwrap();
    }
    assert_eq!(DROPPED.load(Ordering::SeqCst), 41);
    let barrier = Arc::new(Barrier::new(5));
    let mut workers = Vec::new();
    for i in 1..=4 {
        let barrier = barrier.clone();
        workers.push(std::thread::spawn(move || {
            assert_eq!(LOCAL.get(), 0);
            LOCAL.set(100 + i);
            DROP.with(|_| {});
            barrier.wait();
            for _ in 0..20 {
                assert_eq!(LOCAL.get(), 100 + i);
                std::thread::yield_now();
            }
            barrier.wait();
        }));
    }
    barrier.wait();
    assert_eq!(LOCAL.get(), 17);
    barrier.wait();
    for worker in workers {
        worker.join().unwrap();
    }
    assert_eq!(DROPPED.load(Ordering::SeqCst), 45);
    let detached = Arc::new(AtomicUsize::new(0));
    for i in 0..40 {
        let finished = detached.clone();
        drop(std::thread::spawn(move || {
            assert_eq!(LOCAL.get(), 0);
            LOCAL.set(700 + i);
            DROP.with(|_| {});
            std::thread::sleep(Duration::from_millis(1));
            finished.fetch_add(1, Ordering::SeqCst);
        }));
        let deadline = Instant::now() + Duration::from_secs(2);
        while detached.load(Ordering::SeqCst) != i + 1 {
            assert!(Instant::now() < deadline, "detached worker did not finish");
            std::thread::yield_now();
        }
    }
    let deadline = Instant::now() + Duration::from_secs(2);
    while DROPPED.load(Ordering::SeqCst) != 85 {
        assert!(Instant::now() < deadline, "detached TLS destructor missing");
        std::thread::yield_now();
    }
    let oversized = std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(|| {
            panic!("oversized thread must never run");
        });
    assert_eq!(
        oversized.unwrap_err().kind(),
        std::io::ErrorKind::Unsupported
    );
    for _ in 0..20 {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_stack_size(64 * 1024)
            .max_blocking_threads(2)
            .enable_time()
            .build()
            .unwrap();
        runtime.block_on(async {
            let (sender, mut receiver) = tokio::sync::mpsc::channel(2);
            let task = tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(10)).await;
                sender.send(59).await.unwrap();
            });
            assert_eq!(receiver.recv().await, Some(59));
            task.await.unwrap();
        });
        runtime.shutdown_timeout(Duration::from_secs(1));
    }
    println!("MINIK_STD_LIFECYCLE detached=40 destructors=85 runtimes=20 workers=2");
    println!("MINIK_STD_OK threads tls destructors condvar once time alloc tokio");
}
