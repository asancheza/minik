use super::check;
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering::SeqCst};
use minik_user::{self as os, thread};

static HANDLES: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static ARMED: AtomicU32 = AtomicU32::new(0);
static START: AtomicU32 = AtomicU32::new(0);
static DONE: AtomicU32 = AtomicU32::new(0);
static STOP: AtomicU32 = AtomicU32::new(0);
static RETIRING: AtomicU32 = AtomicU32::new(0);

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

pub fn run(args: &str) -> i32 {
    if args.split_whitespace().nth(1) == Some("scheduling-siblings") {
        return siblings(args);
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
    check(
        after.syscalls > before.syscalls
            && after.syscall_latency_us >= before.syscall_latency_us + 20_000,
        "trap-to-dispatch latency includes sleep rather than CPU time",
    );
    let cpu = get(os::runtime::scheduler_info(0)).unwrap();
    check(
        cpu.gate_acquisitions > 0 && cpu.services > 0 && cpu.interactive_services > 0,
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
    os::println!("probe: scheduler classes, latency and default inheritance OK");
    0
}
