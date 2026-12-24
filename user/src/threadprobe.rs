use super::check;
use core::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::SeqCst};
use minik_user::{
    self as os,
    thread::{self, Mutex, Thread},
};

static STARTED: AtomicU32 = AtomicU32::new(0);
static GO: AtomicU32 = AtomicU32::new(0);
static ADDRESS: AtomicUsize = AtomicUsize::new(0);
static HEAP: AtomicUsize = AtomicUsize::new(0);
static VALUE: Mutex<u64> = Mutex::new(0);
static TARGET: AtomicU64 = AtomicU64::new(0);
static OTHER: AtomicU64 = AtomicU64::new(0);
static CLAIMED: AtomicU32 = AtomicU32::new(0);

fn get<T>(value: os::Result<T>) -> T {
    os::require(value, "probe: threads")
}
fn now() -> u64 {
    unsafe { os::raw_syscall(os::MONOTONIC_MS, 0, 0, 0, 0) as u64 }
}
fn raw(number: u64, a: u64, b: u64, c: u64, d: u64) -> i64 {
    unsafe { os::raw_syscall(number, a, b, c, d) }
}

extern "C" fn cpu(argument: usize) -> i64 {
    let local = [argument; 32];
    ADDRESS.store(local.as_ptr() as usize, SeqCst);
    STARTED.store(1, SeqCst);
    let (a, b, c, d): (u64, u64, u64, u64);
    // Neither this loop nor the controlling user's spin loop makes a syscall.
    unsafe {
        core::arch::asm!(
            "2:", "cmp dword ptr [{flag}], 0", "je 2b",
            flag = in(reg) &GO,
            inout("r8") 0x1234_5678_9abc_def0u64 => a,
            inout("r9") 0xfedc_ba98_7654_3210u64 => b,
            inout("r10") 0xdead_beef_0123_4567u64 => c,
            inout("r11") 0x9876_5432_10fe_dcabu64 => d,
            options(nostack),
        );
    }
    check(
        (a, b, c, d)
            == (
                0x1234_5678_9abc_def0,
                0xfedc_ba98_7654_3210,
                0xdead_beef_0123_4567,
                0x9876_5432_10fe_dcab,
            ),
        "timer register preservation",
    );
    check(
        local.iter().all(|&n| n == argument),
        "independent stack contents",
    );
    unsafe { &*(HEAP.load(SeqCst) as *const AtomicU32) }.store(argument as u32, SeqCst);
    argument as i64
}

extern "C" fn increment(_: usize) -> i64 {
    for i in 0..40 {
        let mut value = get(VALUE.lock());
        *value += 1;
        if i % 10 == 0 {
            get(thread::sleep_ms(1));
        }
    }
    -37
}

extern "C" fn delayed(value: usize) -> i64 {
    get(thread::sleep_ms(80));
    value as i64
}

extern "C" fn parked(_: usize) -> i64 {
    while GO.load(SeqCst) == 0 {
        match thread::futex_wait(&GO, 0, 0) {
            Ok(()) | Err(os::WOULD_BLOCK) => {}
            Err(error) => os::fail("park", error),
        }
    }
    91
}

extern "C" fn joiner(_: usize) -> i64 {
    CLAIMED.store(1, SeqCst);
    let mut value = 0i64;
    check(
        raw(
            os::THREAD_JOIN,
            TARGET.load(SeqCst),
            &mut value as *mut i64 as u64,
            0,
            0,
        ) == 0,
        "first joiner wakes",
    );
    value
}

extern "C" fn cycle_a(_: usize) -> i64 {
    while OTHER.load(SeqCst) == 0 {
        get(thread::sleep_ms(1));
    }
    let mut value = 0i64;
    check(
        raw(
            os::THREAD_JOIN,
            OTHER.load(SeqCst),
            &mut value as *mut i64 as u64,
            0,
            0,
        ) == 0,
        "acyclic join edge wakes",
    );
    check(value == 73, "cycle target value");
    74
}

extern "C" fn cycle_b(_: usize) -> i64 {
    get(thread::sleep_ms(15));
    let mut value = 0i64;
    check(
        raw(
            os::THREAD_JOIN,
            TARGET.load(SeqCst),
            &mut value as *mut i64 as u64,
            0,
            0,
        ) == os::DEADLOCK,
        "cyclic join rejected",
    );
    73
}

extern "C" fn waiter(pid: usize) -> i64 {
    CLAIMED.store(1, SeqCst);
    get(os::wait(pid as u64)) as i64
}

extern "C" fn descriptor_worker(fd: usize) -> i64 {
    let mut data = [0; 2];
    check(
        get(os::read(fd as u64, &mut data)) == 2 && &data == b"ab",
        "shared file read",
    );
    get(os::close(fd as u64));
    let peer = os::SocketAddress::new([10, 0, 2, 15], 12345);
    check(
        raw(
            os::SOCKET_BIND,
            TARGET.load(SeqCst),
            &peer as *const _ as u64,
            0,
            0,
        ) == 0,
        "worker owns process socket",
    );
    0
}

extern "C" fn pipe_worker(fd: usize) -> i64 {
    get(thread::sleep_ms(15));
    get(os::write_all(fd as u64, &[42; 2048]));
    get(os::close(fd as u64));
    82
}

extern "C" fn terminate(mode: usize) -> i64 {
    get(os::pipe());
    core::mem::forget(get(os::Socket::new(os::UDP)));
    match mode {
        0 => os::exit(29),
        1 => unsafe {
            core::arch::asm!("ud2", options(noreturn));
        },
        2 => {
            let local = 0u64;
            let guard = (&local as *const u64 as u64 & !0x1ffff) - 1;
            unsafe {
                core::ptr::read_volatile(guard as *const u8);
            }
            os::exit(1)
        }
        _ => unsafe {
            core::arch::asm!("jmp rsp", options(noreturn));
        },
    }
}

extern "C" fn survivor(_: usize) -> i64 {
    get(thread::sleep_ms(15));
    // The main task has exited, but its process resources remain alive.
    get(os::write_fd(
        1,
        b"probe: worker survives main THREAD_EXIT\n",
    ));
    0
}

pub fn run(args: &str) -> i32 {
    let mut words = args.split_whitespace().skip(1);
    match words.next().unwrap_or("") {
        "threads-child" => {
            get(thread::sleep_ms(200));
            return 37;
        }
        "threads-exit" | "threads-fault" | "threads-guard" | "threads-nx" => {
            let mode = match args.split_whitespace().nth(1).unwrap() {
                "threads-exit" => 0,
                "threads-fault" => 1,
                "threads-guard" => 2,
                _ => 3,
            };
            get(Thread::spawn(terminate, mode));
            loop {
                core::hint::spin_loop();
            }
        }
        "threads-main-exit" => {
            get(Thread::spawn(survivor, 0));
            thread::exit(99)
        }
        "threads-tls" => return tls_concurrent(words.next().unwrap_or("")),
        "threads-capacity" => {
            let mut workers = [const { None }; 32];
            let mut count = 0;
            if words.next().is_none() {
                for item in &mut workers[..8] {
                    *item = Some(get(Thread::spawn(parked, 0)));
                    count += 1;
                }
                check(
                    get(os::wait(get(os::spawn("probe threads-capacity final")))) == 0,
                    "nested task exhaustion",
                );
            } else {
                loop {
                    match Thread::spawn(parked, 0) {
                        Ok(worker) => {
                            workers[count] = Some(worker);
                            count += 1;
                        }
                        Err(os::NO_TASK) => break,
                        Err(error) => os::fail("global task exhaustion", error),
                    }
                }
                check(count > 0 && count < 16, "global task capacity");
            }
            GO.store(1, SeqCst);
            get(thread::futex_wake(&GO, 32));
            for worker in workers[..count].iter_mut() {
                check(get(worker.take().unwrap().join()) == 91, "capacity join");
            }
            return 0;
        }
        _ => {}
    }

    let heap = get(os::allocate_pages(1)).cast::<AtomicU32>();
    unsafe {
        heap.write(AtomicU32::new(0));
    }
    HEAP.store(heap as usize, SeqCst);
    let baseline = get(os::memory_info()).free_pages;
    for _ in 0..4 {
        STARTED.store(0, SeqCst);
        GO.store(0, SeqCst);
        let worker = get(Thread::spawn(cpu, 123));
        while STARTED.load(SeqCst) == 0 {
            core::hint::spin_loop();
        }
        let main_local = 7u64;
        check(
            ADDRESS
                .load(SeqCst)
                .abs_diff(&main_local as *const _ as usize)
                > 65536,
            "distinct user stacks",
        );
        GO.store(1, SeqCst);
        check(get(worker.join()) == 123, "CPU-bound join result");
        check(unsafe { &*heap }.load(SeqCst) == 123, "shared heap write");
        check(
            get(os::memory_info()).free_pages == baseline,
            "thread stack/table reclamation",
        );
    }
    os::println!(
        "probe: syscall-free timer progress, registers and shared data/independent stacks OK"
    );

    let start = now();
    get(thread::sleep_ms(35));
    check(now() >= start + 35, "sleep deadline");
    check(
        thread::sleep_ms(os::MAX_SLEEP_MS + 1) == Err(os::INVALID),
        "sleep bounds",
    );
    get(thread::sleep_ms(0));
    check(
        thread::futex_wait(&GO, 7, 1) == Err(os::WOULD_BLOCK),
        "futex compare before sleep",
    );
    let start = now();
    check(
        thread::futex_wait(&GO, 1, 25) == Err(os::TIMED_OUT),
        "futex timeout",
    );
    check(now() >= start + 25, "futex timeout deadline");
    check(get(thread::futex_wake(&GO, 0)) == 0, "zero wake");
    for (number, a, b, c) in [
        (os::FUTEX_WAIT, 1, 0, 1),
        (os::FUTEX_WAKE, u64::MAX, 1, 0),
        (os::FUTEX_WAIT, 0x400000, 0, 1),
        (os::FUTEX_WAIT, &GO as *const _ as u64 + 1, 0, 1),
        (
            os::FUTEX_WAIT,
            &GO as *const _ as u64,
            1,
            os::MAX_SLEEP_MS + 1,
        ),
        (os::THREAD_CREATE, u64::MAX, 0, cpu as usize as u64),
        (
            os::THREAD_CREATE,
            &GO as *const _ as u64,
            0,
            cpu as usize as u64,
        ),
        (os::THREAD_CREATE, cpu as usize as u64, 0, u64::MAX),
    ] {
        check(
            raw(number, a, b, c, 0) == os::INVALID,
            "invalid futex/entry/trampoline pointer",
        );
    }
    check(
        raw(
            os::THREAD_CREATE,
            cpu as usize as u64,
            0,
            cpu as usize as u64,
            1,
        ) == os::INVALID,
        "caller-supplied stack/context rejected",
    );
    let mut value = 0i64;
    check(
        raw(
            os::THREAD_JOIN,
            thread::id(),
            &mut value as *mut _ as u64,
            0,
            0,
        ) == os::DEADLOCK,
        "self join",
    );
    check(
        raw(os::THREAD_JOIN, u64::MAX, &mut value as *mut _ as u64, 0, 0) == os::NO_TASK,
        "invalid tid",
    );
    let worker = get(Thread::spawn(delayed, 61));
    check(
        raw(os::THREAD_JOIN, worker.id(), u64::MAX, 0, 0) == os::INVALID,
        "invalid join result",
    );
    check(get(worker.join()) == 61, "blocking join");

    let worker = get(Thread::spawn(delayed, 62));
    let tid = worker.id();
    TARGET.store(tid, SeqCst);
    let first = get(Thread::spawn(joiner, 0));
    while CLAIMED.load(SeqCst) == 0 {
        get(thread::sleep_ms(1));
    }
    get(thread::sleep_ms(5));
    check(worker.join() == Err(os::BUSY), "single join claimant");
    check(get(first.join()) == 62, "join claimant result");
    check(
        raw(os::THREAD_JOIN, tid, &mut value as *mut _ as u64, 0, 0) == os::NO_TASK,
        "stale join",
    );
    let a = get(Thread::spawn(cycle_a, 0));
    TARGET.store(a.id(), SeqCst);
    let b = get(Thread::spawn(cycle_b, 0));
    OTHER.store(b.id(), SeqCst);
    check(get(a.join()) == 74, "join cycle recovery");
    // B was joined by A, not by the leader.
    check(b.join() == Err(os::NO_TASK), "consumed join");

    let workers = [
        get(Thread::spawn(increment, 0)),
        get(Thread::spawn(increment, 0)),
        get(Thread::spawn(increment, 0)),
        get(Thread::spawn(increment, 0)),
    ];
    for worker in workers {
        check(get(worker.join()) == -37, "signed join result");
    }
    check(*get(VALUE.lock()) == 160, "mutex contention shared data");
    os::println!(
        "probe: blocking sleep, futex compare/wake/timeout, mutex and join/deadlock bounds OK"
    );

    let pid = get(os::spawn("probe threads-child"));
    CLAIMED.store(0, SeqCst);
    let worker = get(Thread::spawn(waiter, pid as usize));
    while CLAIMED.load(SeqCst) == 0 {
        get(thread::sleep_ms(1));
    }
    get(thread::sleep_ms(5));
    check(
        os::wait(pid) == Err(os::BUSY),
        "single process wait claimant",
    );
    check(get(worker.join()) == 37, "worker wait ownership/wakeup");
    let fd = get(os::open("/etc/motd", os::OPEN_READ));
    get(os::close(fd));
    let fd = get(os::open(
        "/tmp/thread-file",
        os::OPEN_READ | os::OPEN_WRITE | os::OPEN_CREATE,
    ));
    get(os::write_all(fd, b"abcd"));
    get(os::seek(fd, 0, 0));
    get(os::dup2(fd, 15));
    let socket = get(os::Socket::new(os::UDP));
    TARGET.store(socket.handle(), SeqCst);
    check(
        get(get(Thread::spawn(descriptor_worker, fd as usize)).join()) == 0,
        "descriptor worker",
    );
    check(os::close(fd) == Err(os::BAD_FD), "shared close");
    let mut data = [0; 2];
    check(
        get(os::read(15, &mut data)) == 2 && &data == b"cd",
        "shared offset",
    );
    get(os::close(15));
    get(socket.close());
    let [r, w] = get(os::pipe());
    let worker = get(Thread::spawn(pipe_worker, w as usize));
    let mut total = 0;
    let mut data = [0; 257];
    loop {
        let n = get(os::read(r, &mut data));
        if n == 0 {
            break;
        }
        check(data[..n].iter().all(|&b| b == 42), "thread pipe integrity");
        total += n;
    }
    check(
        total == 2048 && get(worker.join()) == 82,
        "blocking thread pipe wakeups",
    );
    get(os::close(r));
    os::println!("probe: process-owned child waits, shared descriptors/offsets/sockets and blocking pipes OK");

    GO.store(0, SeqCst);
    let mut workers = [const { None }; 32];
    for item in &mut workers[..8] {
        *item = Some(get(Thread::spawn(parked, 0)));
    }
    check(
        get(os::wait(get(os::spawn("probe threads-capacity")))) == 0,
        "global capacity rollback",
    );
    let mut count = 8;
    loop {
        match Thread::spawn(parked, 0) {
            Ok(worker) => {
                workers[count] = Some(worker);
                count += 1;
            }
            Err(os::NO_TASK | os::NO_MEMORY) => break,
            Err(error) => os::fail("thread capacity", error),
        }
    }
    check((8..32).contains(&count), "bounded thread memory/tasks");
    let exhausted = get(os::memory_info()).free_pages;
    for _ in 0..8 {
        check(
            matches!(Thread::spawn(parked, 0), Err(os::NO_TASK | os::NO_MEMORY)),
            "exhaustion stable error",
        );
        check(
            get(os::memory_info()).free_pages == exhausted,
            "failed thread allocation rollback",
        );
    }
    GO.store(1, SeqCst);
    get(thread::futex_wake(&GO, 32));
    for worker in workers[..count].iter_mut() {
        check(get(worker.take().unwrap().join()) == 91, "wake all parked");
    }
    check(
        get(os::memory_info()).free_pages == baseline,
        "capacity page baseline",
    );
    for _ in 0..3 {
        for (command, code) in [
            ("probe threads-exit", 29),
            ("probe threads-fault", 134),
            ("probe threads-guard", 142),
            ("probe threads-nx", 142),
            ("probe threads-main-exit", 0),
        ] {
            check(
                get(os::wait(get(os::spawn(command)))) == code,
                "process/thread exit/fault status",
            );
            check(
                get(os::memory_info()).free_pages == baseline,
                "process/thread cleanup baseline",
            );
        }
    }
    os::println!("probe: task/memory exhaustion rollback, process/thread exit/fault/guard/NX cleanup and equal page baselines OK");
    0
}

static URL: Mutex<([u8; 192], usize)> = Mutex::new(([0; 192], 0));

extern "C" fn https_worker(_: usize) -> i64 {
    let url = get(URL.lock());
    match os::http::get(core::str::from_utf8(&url.0[..url.1]).unwrap()) {
        Ok(response) => {
            check(
                response.body() == b"saved secure bytes\n",
                "concurrent TLS owner response",
            );
            0
        }
        Err(error) => {
            os::println!("probe: TLS owner failed: {}", error);
            os::exit(1)
        }
    }
}

fn tls_concurrent(url: &str) -> i32 {
    {
        let mut stored = get(URL.lock());
        stored.0[..url.len()].copy_from_slice(url.as_bytes());
        stored.1 = url.len();
    }
    let worker = get(Thread::spawn(https_worker, 0));
    // The fixture delays records between syscalls; ownership spans preemption.
    get(thread::sleep_ms(50));
    match os::http::get(url) {
        Err(os::http::Error::TlsPlatform("session ownership", os::BUSY)) => {}
        _ => {
            os::println!("probe: FAILED: concurrent TLS ownership rejection");
            os::exit(1);
        }
    }
    check(get(worker.join()) == 0, "TLS owner completion");
    check(os::http::get(url).is_ok(), "TLS session release/reuse");
    os::println!("probe: concurrent TLS rejected, owner preserved and arena reusable OK");
    0
}
