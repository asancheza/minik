use super::check;
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering::SeqCst};
use minik_user::{self as os, thread};

static HANDLES: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static ARMED: AtomicU32 = AtomicU32::new(0);
static START: AtomicU32 = AtomicU32::new(0);
static DONE: AtomicU32 = AtomicU32::new(0);
static STOP: AtomicU32 = AtomicU32::new(0);
static RETIRING: AtomicU32 = AtomicU32::new(0);
static COMPLETION: AtomicU32 = AtomicU32::new(0);
static COUNTERS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

fn get<T>(value: os::Result<T>) -> T {
    os::require(value, "probe: scheduling")
}

fn until(mut ready: impl FnMut() -> bool) {
    let deadline = get(os::monotonic_ms()) + 2000;
    while !ready() {
        check(
            get(os::monotonic_ms()) < deadline,
            "bounded sibling progress",
        );
        os::yield_now();
    }
}

extern "C" fn normal_worker(_: usize) -> i64 {
    check(
        get(os::runtime::scheduling_class()) == os::SCHEDULING_NORMAL,
        "worker does not inherit interactive",
    );
    17
}

extern "C" fn cpu_worker(index: usize) -> i64 {
    let class = [
        os::SCHEDULING_INTERACTIVE,
        os::SCHEDULING_NORMAL,
        os::SCHEDULING_BACKGROUND,
    ][index];
    get(os::runtime::set_scheduling_class(class));
    while STOP.load(SeqCst) == 0 {
        COUNTERS[index].fetch_add(1, SeqCst);
        core::hint::spin_loop();
    }
    let info = get(os::runtime::task_scheduling_info());
    check(
        info.class == class && info.services != 0,
        "configured CPU worker class preserved",
    );
    index as i64
}

extern "C" fn receiver(index: usize) -> i64 {
    while START.load(SeqCst) <= index as u32 {
        os::yield_now();
    }
    let mut byte = [0u8];
    let mut request = os::SocketIo {
        peer: os::SocketAddress::default(),
        buffer: byte.as_mut_ptr() as u64,
        length: 1,
        timeout_ms: 5000,
    };
    ARMED.fetch_or(1 << index, SeqCst);
    let result = unsafe {
        os::raw_syscall(
            os::SOCKET_RECV,
            HANDLES[index].load(SeqCst),
            &mut request as *mut _ as u64,
            0,
            0,
        )
    };
    check(
        RETIRING.load(SeqCst) == 0,
        "retired sibling never returns to user",
    );
    check(
        result == 1 && byte[0] == b'A' + index as u8,
        "each socket receives its owned byte",
    );
    DONE.fetch_or(1 << index, SeqCst);
    while STOP.load(SeqCst) == 0 {
        os::yield_now();
    }
    10 + index as i64
}

fn siblings(args: &str) -> i32 {
    let port = args
        .split_whitespace()
        .nth(2)
        .unwrap()
        .parse::<u16>()
        .unwrap();
    let mode = args.split_whitespace().nth(3).unwrap_or("progress");
    let first = get(os::Socket::new(os::UDP));
    let second = get(os::Socket::new(os::UDP));
    get(first.bind(os::SocketAddress::new([0; 4], port)));
    get(second.bind(os::SocketAddress::new([0; 4], port + 1)));
    HANDLES[0].store(first.handle(), SeqCst);
    HANDLES[1].store(second.handle(), SeqCst);
    let a = get(thread::Thread::spawn(receiver, 0));
    let b = get(thread::Thread::spawn(receiver, 1));
    START.store(1, SeqCst);
    until(|| ARMED.load(SeqCst) == 1);
    get(thread::sleep_ms(20));
    START.store(2, SeqCst);
    until(|| ARMED.load(SeqCst) == 3);
    os::println!("probe: sibling receives armed");
    if mode != "progress" {
        get(thread::sleep_ms(200));
        RETIRING.store(1, SeqCst);
        if mode == "fault" {
            unsafe {
                core::arch::asm!("ud2", options(noreturn));
            }
        }
        os::exit(37);
    }
    until(|| DONE.load(SeqCst) & 2 != 0);
    check(
        DONE.load(SeqCst) == 2,
        "second handle completes while first is held",
    );
    let info = get(os::runtime::task_scheduling_info());
    check(
        info.syscalls > 0,
        "sibling leaf diagnostics advance during held receive",
    );
    os::println!("probe: second sibling completed before first release");
    until(|| DONE.load(SeqCst) == 3);
    STOP.store(1, SeqCst);
    check(
        get(a.join()) == 10 && get(b.join()) == 11,
        "both sibling jobs joined exactly once",
    );
    let stale = first.handle();
    get(first.close());
    get(second.close());
    let replacement = get(os::Socket::new(os::UDP));
    check(
        replacement.handle() != stale,
        "socket handles are not recycled",
    );
    check(
        unsafe { os::raw_syscall(os::SOCKET_CLOSE, stale, 0, 0, 0) } == os::BAD_SOCKET,
        "stale handle cannot close a replacement",
    );
    get(replacement.close());
    os::println!("probe: sibling concurrency and exact joins OK");
    0
}

extern "C" fn alias_writer(index: usize) -> i64 {
    while START.load(SeqCst) == 0 {
        os::yield_now();
    }
    ARMED.fetch_or(1 << index, SeqCst);
    check(
        get(os::write_fd(
            HANDLES[index].load(SeqCst),
            &[index as u8 + 1; 1024],
        )) == 1024,
        "alias writer acknowledged once",
    );
    index as i64
}

fn aliases() -> i32 {
    let fd = get(os::open("/data/io-pending", os::OPEN_READ | os::OPEN_WRITE));
    get(os::dup2(fd, 15));
    HANDLES[0].store(fd, SeqCst);
    HANDLES[1].store(15, SeqCst);
    let a = get(thread::Thread::spawn(alias_writer, 0));
    let b = get(thread::Thread::spawn(alias_writer, 1));
    START.store(1, SeqCst);
    until(|| ARMED.load(SeqCst) == 3);
    os::println!("probe: alias disk jobs ready");
    let mut go = [0];
    check(
        get(os::read(0, &mut go)) == 1 && go == [b'G'],
        "host confirms held real write",
    );
    get(os::runtime::task_scheduling_info());
    os::println!("probe: alias sibling leaf progress while disk held");
    check(
        get(a.join()) == 0 && get(b.join()) == 1,
        "both OFD alias writers join",
    );
    check(
        get(os::seek(fd, 0, 1)) == 2048,
        "aliases share one exact final offset",
    );
    get(os::seek(15, 0, 0));
    let mut bytes = [0; 2048];
    check(
        get(os::read(fd, &mut bytes)) == bytes.len(),
        "both alias writes persist",
    );
    let mut seen = 0u8;
    for chunk in bytes.chunks(1024) {
        check(
            matches!(chunk[0], 1 | 2) && chunk.iter().all(|&byte| byte == chunk[0]),
            "each OFD alias owns a contiguous write",
        );
        check(
            seen & (1 << chunk[0]) == 0,
            "OFD alias writes are not overwritten or duplicated",
        );
        seen |= 1 << chunk[0];
    }
    get(os::close(15));
    get(os::close(fd));
    os::println!("probe: shared OFD aliases preserve serialization and exact offsets OK");
    0
}

extern "C" fn complete(_: usize) -> i64 {
    get(thread::sleep_ms(20));
    COMPLETION.fetch_add(1, SeqCst);
    get(thread::futex_wake(&COMPLETION, 1));
    0
}

fn desktop() -> i32 {
    let display = get(os::display::Display::acquire());
    check(
        get(display.wait_events(0, None, &mut [], os::DESKTOP_READY_DEADLINE))
            == os::DESKTOP_READY_DEADLINE,
        "empty poll array nonblocking deadline",
    );
    let mut request = os::DesktopWait {
        events: os::DESKTOP_READY_DEADLINE,
        ..Default::default()
    };
    request.events = 0;
    check(
        unsafe { os::raw_syscall(os::DESKTOP_WAIT, &request as *const _ as u64, 0, 0, 0) }
            == os::INVALID,
        "desktop wait cannot disable its deadline",
    );
    request.events = 15;
    request.count = 1;
    request.fds = u64::MAX;
    check(
        unsafe { os::raw_syscall(os::DESKTOP_WAIT, &request as *const _ as u64, 0, 0, 0) }
            == os::INVALID,
        "desktop poll array validated before registration",
    );
    let [reader, writer] = get(os::pipe());
    get(os::write_fd(writer, b"x"));
    let mut fds = [os::PollFd {
        fd: reader as i64,
        events: os::POLL_READ,
        revents: 0,
    }];
    let flags = get(display.wait_events(get(os::monotonic_ms()) + 500, None, &mut fds, 12));
    check(
        flags == os::DESKTOP_READY_FDS && fds[0].revents & os::POLL_READ != 0,
        "joint wait reports existing descriptor readiness without consuming data",
    );
    check(
        get(os::read(reader, &mut [0])) == 1,
        "wait leaves pipe data queued",
    );
    let notifier = get(thread::Thread::spawn(complete, 0));
    let flags = get(display.wait_events(
        get(os::monotonic_ms()) + 500,
        Some((&COMPLETION, 0)),
        &mut [],
        10,
    ));
    check(
        flags == os::DESKTOP_READY_COMPLETION,
        "completion wake has no lost registration window",
    );
    check(get(notifier.join()) == 0, "completion notifier joined");
    let start = get(os::monotonic_ms());
    check(
        get(display.wait_events(start + 20, None, &mut [], 8)) == os::DESKTOP_READY_DEADLINE
            && get(os::monotonic_ms()) >= start + 20,
        "masked sources still honor absolute deadline",
    );
    get(display.block(0, 0, 2, 2, 2, &[0x00204060; 4]));
    get(os::close(reader));
    get(os::close(writer));
    drop(display);
    os::println!("probe: desktop wait masks, deadlines, copy validation and completion OK");
    0
}

pub fn run(args: &str) -> i32 {
    match args.split_whitespace().nth(1) {
        Some("scheduling-siblings") => return siblings(args),
        Some("scheduling-alias") => return aliases(),
        Some("scheduling-desktop") => return desktop(),
        Some("scheduling-denied") => {
            get(os::control::set_identity(1001, 1001));
            check(
                os::runtime::set_scheduling_class(os::SCHEDULING_INTERACTIVE)
                    == Err(os::PERMISSION),
                "unprivileged task cannot elevate its class",
            );
            check(
                matches!(os::runtime::scheduler_info(0), Err(os::PERMISSION)),
                "global scheduler snapshot remains privileged",
            );
            get(os::runtime::set_scheduling_class(os::SCHEDULING_BACKGROUND));
            get(os::runtime::task_scheduling_info());
            os::println!("probe: scheduler permissions OK");
            return 0;
        }
        _ => {}
    }
    check(
        get(os::runtime::scheduling_class()) == os::SCHEDULING_NORMAL,
        "initial normal class",
    );
    check(
        os::runtime::set_scheduling_class(99) == Err(os::INVALID),
        "unknown class rejected",
    );
    check(
        unsafe { os::raw_syscall(os::TASK_SCHEDULING, 0, 1, 0, 0) } == os::INVALID,
        "query reserved argument rejected",
    );
    check(
        unsafe { os::raw_syscall(os::TASK_SCHEDULING, 2, u64::MAX, 0, 0) } == os::INVALID,
        "task metrics output preflight",
    );
    let previous = get(os::runtime::set_scheduling_class(
        os::SCHEDULING_INTERACTIVE,
    ));
    check(
        previous == os::SCHEDULING_NORMAL,
        "set returns previous class",
    );
    check(
        get(thread::Thread::spawn(normal_worker, 0).and_then(|thread| thread.join())) == 17,
        "new thread normal default",
    );
    let before = get(os::runtime::task_scheduling_info());
    get(thread::sleep_ms(20));
    let after = get(os::runtime::task_scheduling_info());
    // The sleep deadline is rounded to milliseconds; its minimum duration is 19 ms.
    check(
        after.syscalls > before.syscalls
            && after.syscall_latency_us >= before.syscall_latency_us + 19_000,
        "trap-to-dispatch latency includes sleep rather than CPU time",
    );
    // Migrating tasks need not be serviced on CPU 0.
    let (mut gate_active, mut services, mut interactive_service) = (false, false, false);
    for index in 0..4 {
        if let Some(info) = get(os::runtime::scheduler_info(index)) {
            gate_active |= info.gate_acquisitions != 0;
            services |= info.services != 0;
            interactive_service |= info.interactive_services != 0;
            os::println!(
                "probe: scheduler CPU{} gate={} services={} interactive={}",
                index, info.gate_acquisitions, info.services, info.interactive_services
            );
        }
    }
    check(
        gate_active && services && interactive_service,
        "live gate and interactive service metrics",
    );
    check(
        get(os::runtime::scheduler_info(4)).is_none(),
        "scheduler CPU enumeration end",
    );
    check(
        get(os::runtime::set_scheduling_class(previous)) == os::SCHEDULING_INTERACTIVE,
        "explicit class restoration",
    );
    let a = get(thread::Thread::spawn(cpu_worker, 0));
    let b = get(thread::Thread::spawn(cpu_worker, 1));
    let c = get(thread::Thread::spawn(cpu_worker, 2));
    get(thread::sleep_ms(200));
    STOP.store(1, SeqCst);
    check(
        get(a.join()) == 0 && get(b.join()) == 1 && get(c.join()) == 2,
        "all scheduling classes finish under CPU pressure",
    );
    check(
        COUNTERS.iter().all(|counter| counter.load(SeqCst) != 0),
        "background is not starved by CPU-only interactive work",
    );
    os::println!("probe: scheduler classes, latency and default inheritance OK");
    0
}
