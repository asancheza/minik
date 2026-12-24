use super::check;
use core::{
    arch::x86_64::__cpuid,
    sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::SeqCst},
};
use minik_user::{
    self as os, control as ctl,
    thread::{self, Thread},
};

const WORKERS: usize = 8;
const MARKER: u64 = 0x1234_5678_9abc_def0;
static IDS: [AtomicU32; 4] = [const { AtomicU32::new(u32::MAX) }; 4];
static MASK: AtomicU32 = AtomicU32::new(0);
static STOP: AtomicU32 = AtomicU32::new(0);
static STARTED: AtomicU32 = AtomicU32::new(0);
static POINTER: AtomicUsize = AtomicUsize::new(0);
static SEEN: [AtomicUsize; WORKERS] = [const { AtomicUsize::new(0) }; WORKERS];
static ACTIVE: [AtomicU32; WORKERS] = [const { AtomicU32::new(0) }; WORKERS];
static COUNTERS: [AtomicU64; WORKERS] = [const { AtomicU64::new(0) }; WORKERS];
static STACK_ADDRESS: AtomicUsize = AtomicUsize::new(0);
static REVOKED: AtomicU32 = AtomicU32::new(0);
static PRIMED: AtomicU32 = AtomicU32::new(0);

fn get<T>(value: os::Result<T>) -> T {
    os::require(value, "probe: smp")
}

fn lapic() -> u32 {
    unsafe { __cpuid(1) }.ebx >> 24
}

fn sample_cpu() {
    let id = lapic();
    let logical = IDS.iter().position(|entry| entry.load(SeqCst) == id);
    check(
        logical.is_some(),
        "user CPUID is in advertised CPU topology",
    );
    MASK.fetch_or(1 << logical.unwrap(), SeqCst);
}

fn until(mut ready: impl FnMut() -> bool) {
    let deadline = get(os::monotonic_ms()) + 5000;
    while !ready() {
        check(get(os::monotonic_ms()) < deadline, "bounded SMP progress");
        get(thread::sleep_ms(2));
    }
}

extern "C" fn worker(index: usize) -> i64 {
    check(
        ACTIVE[index].compare_exchange(0, 1, SeqCst, SeqCst).is_ok(),
        "one execution per task",
    );
    let tid = thread::id();
    let local = [MARKER ^ index as u64; 32];
    STARTED.fetch_add(1, SeqCst);
    while STOP.load(SeqCst) == 0 {
        sample_cpu();
        let address = POINTER.load(SeqCst);
        if address != 0 {
            check(
                unsafe { (*(address as *const AtomicU64)).load(SeqCst) } == MARKER,
                "remote mapping and shared atomic contents",
            );
            SEEN[index].store(address, SeqCst);
        }
        COUNTERS[index].fetch_add(1, SeqCst);
        check(
            local.iter().all(|&value| value == MARKER ^ index as u64),
            "parallel task stack/register preservation",
        );
    }
    check(thread::id() == tid, "stable task identity across migration");
    ACTIVE[index].store(0, SeqCst);
    -(index as i64) - 1
}

extern "C" fn victim(index: usize) -> i64 {
    STARTED.fetch_or(1 << index, SeqCst);
    loop {
        // Mix syscall-free user execution with entry/iret/gate-wait windows.
        for _ in 0..64 {
            COUNTERS[index].fetch_add(1, SeqCst);
            core::hint::spin_loop();
        }
        get(os::cpu_current());
        os::yield_now();
    }
}

extern "C" fn old_stack(_: usize) -> i64 {
    let local = AtomicU64::new(MARKER);
    STACK_ADDRESS.store(&local as *const _ as usize, SeqCst);
    while STOP.load(SeqCst) == 0 {
        core::hint::spin_loop();
    }
    check(local.load(SeqCst) == MARKER, "live worker stack");
    17
}

extern "C" fn stale_observer(_: usize) -> i64 {
    let address = STACK_ADDRESS.load(SeqCst);
    while REVOKED.load(SeqCst) == 0 {
        // Stop priming before join can unmap the target stack.
        if STOP.load(SeqCst) == 0 {
            check(
                unsafe { (*(address as *const AtomicU64)).load(SeqCst) } == MARKER,
                "prime remote shared stack translation",
            );
            let id = lapic();
            let logical = IDS
                .iter()
                .position(|entry| entry.load(SeqCst) == id)
                .unwrap();
            PRIMED.fetch_or(1 << logical, SeqCst);
        }
    }
    unsafe { core::ptr::read_volatile(address as *const u64) };
    os::println!("probe: FAILED: stale stack translation survived remote unmap");
    os::exit(1)
}

fn child(mode: &str) -> i32 {
    if mode == "smp-stale" {
        let mut count = 0;
        while let Some(info) = get(os::cpu_info(count)) {
            IDS[count].store(info.lapic_id as u32, SeqCst);
            count += 1;
        }
        let task = get(Thread::spawn(old_stack, 0));
        until(|| STACK_ADDRESS.load(SeqCst) != 0);
        let address = STACK_ADDRESS.load(SeqCst);
        check(
            unsafe { (*(address as *const AtomicU64)).load(SeqCst) } == MARKER,
            "prime shared stack translation",
        );
        for _ in 0..4 {
            let _ = get(Thread::spawn(stale_observer, 0));
        }
        until(|| PRIMED.load(SeqCst) == (1 << count) - 1);
        STOP.store(1, SeqCst);
        check(get(task.join()) == 17, "stale-stack worker join");
        REVOKED.store(1, SeqCst);
        loop {
            core::hint::spin_loop();
        }
    }
    get(os::pipe());
    core::mem::forget(get(os::Socket::new(os::UDP)));
    get(os::allocate_pages(8));
    for index in 0..6 {
        let _ = get(Thread::spawn(victim, index));
    }
    until(|| STARTED.load(SeqCst) == 63);
    if mode == "smp-fault" {
        unsafe { core::arch::asm!("ud2", options(noreturn)) };
    }
    os::exit(29)
}

fn free() -> u64 {
    get(os::memory_info()).free_pages
}

fn copy_without_rendezvous(count: usize) {
    let mut tasks = [const { None }; 3];
    for (index, task) in tasks.iter_mut().enumerate().take(count - 1) {
        *task = Some(get(Thread::spawn(worker, index)));
    }
    until(|| STARTED.load(SeqCst) == count as u32 - 1);
    get(thread::sleep_ms(40));
    MASK.store(0, SeqCst);
    let deadline = get(os::monotonic_ms()) + 5000;
    while MASK.load(SeqCst) != (1 << count) - 1 {
        sample_cpu();
        check(
            get(os::monotonic_ms()) < deadline,
            "all copy observers running in user mode",
        );
    }
    let ipis = || {
        (0..count)
            .map(|index| get(os::cpu_info(index)).unwrap().ipis)
            .sum::<u64>()
    };
    let before = ipis();
    for _ in 0..32 {
        get(os::memory_info());
        check(get(os::cpu_current()) < count, "CPU identity while copying");
    }
    check(
        ipis() == before,
        "user-copy validation must not rendezvous peers",
    );
    STOP.store(1, SeqCst);
    for (index, task) in tasks.iter_mut().enumerate().take(count - 1) {
        check(
            get(task.take().unwrap().join()) == -(index as i64) - 1,
            "copy observer join",
        );
    }
    STARTED.store(0, SeqCst);
    STOP.store(0, SeqCst);
    MASK.store(0, SeqCst);
    os::println!("probe: smp user-copy validation does not rendezvous peers OK");
}

pub fn run(args: &str) -> i32 {
    let mut words = args.split_whitespace().skip(1);
    let mode = words.next().unwrap_or("");
    if mode != "smp" {
        return child(mode);
    }
    let mut count = 0;
    let mut before = [os::CpuInfo::default(); 4];
    while let Some(info) = get(os::cpu_info(count)) {
        check(count < 4, "bounded CPU enumeration");
        check(
            info.logical_id == count as u64 && info.online == 1,
            "online logical CPU enumeration",
        );
        IDS[count].store(info.lapic_id as u32, SeqCst);
        before[count] = info;
        count += 1;
    }
    check(count != 0, "at least one online CPU");
    if let Some(expected) = words.next() {
        check(
            expected.parse::<usize>() == Ok(count),
            "requested CPU matrix",
        );
    }
    check(get(os::cpu_current()) < count, "native CPU identity bounds");
    check(
        unsafe { os::raw_syscall(os::CPU_INFO, 0, u64::MAX, 0, 0) } == os::INVALID
            && unsafe { os::raw_syscall(os::CPU_INFO, 0, 0, 1, 0) } == os::INVALID,
        "CPU record pointer and reserved argument bounds",
    );
    sample_cpu();
    copy_without_rendezvous(count);
    let parent = get(ctl::group_create(1));
    let first = get(ctl::group_create(parent));
    let second = get(ctl::group_create(parent));
    get(ctl::group_attach(0, first));
    let baseline = free();
    let mut tasks = [const { None }; WORKERS];
    for (index, task) in tasks.iter_mut().enumerate() {
        *task = Some(get(Thread::spawn(worker, index)));
    }
    until(|| STARTED.load(SeqCst) == WORKERS as u32);
    let expected = (1 << count) - 1;
    until(|| MASK.load(SeqCst) == expected);
    check(
        get(ctl::group_info(parent)).tasks == 9,
        "parallel siblings charged exactly once",
    );
    get(ctl::group_limit(
        parent,
        os::GroupLimits {
            tasks: 9,
            ..os::GroupLimits::default()
        },
    ));
    check(
        matches!(Thread::spawn(worker, 0), Err(os::QUOTA)),
        "hierarchical task cap with running siblings",
    );
    let old_pages = get(ctl::group_info(parent)).pages;
    for _ in 0..8 {
        let page = get(os::allocate_pages(1)).cast::<AtomicU64>();
        unsafe { page.write(AtomicU64::new(MARKER)) };
        POINTER.store(page as usize, SeqCst);
        until(|| SEEN.iter().all(|seen| seen.load(SeqCst) == page as usize));
    }
    let allocated = get(ctl::group_info(parent)).pages - old_pages;
    get(ctl::group_attach(0, second));
    let old = get(ctl::group_info(first));
    let new = get(ctl::group_info(second));
    check(
        old.pages == 0
            && old.tasks == 0
            && old.processes == 0
            && new.tasks == 9
            && new.processes == 1
            && get(ctl::group_info(parent)).pages == new.pages,
        "atomic cross-core group transfer without ancestor double charge",
    );
    get(thread::sleep_ms(40));
    check(
        get(ctl::group_info(parent)).cpu_total_ms > 0,
        "per-CPU execution charged to aggregate hierarchy",
    );
    STOP.store(1, SeqCst);
    for (index, task) in tasks.iter_mut().enumerate() {
        check(
            get(task.take().unwrap().join()) == -(index as i64) - 1
                && COUNTERS[index].load(SeqCst) != 0
                && ACTIVE[index].load(SeqCst) == 0,
            "all oversubscribed tasks progress and join exactly once",
        );
    }
    check(
        free() + allocated == baseline,
        "exact parallel stack/table reclamation",
    );
    check(
        get(ctl::group_info(parent)).tasks == 1,
        "exact joined task quota",
    );
    get(ctl::group_attach(0, 1));
    get(ctl::group_remove(first));
    get(ctl::group_remove(second));
    get(ctl::group_remove(parent));
    os::println!(
        "probe: smp CPUs={} user-CPUID-mask={:#x}; AP user execution, preemption and no-double-dispatch OK",
        count, MASK.load(SeqCst),
    );
    os::println!("probe: smp live mappings, shared atomics, migration, hierarchy transfer and exact stack baselines OK");
    let baseline = free();
    for _ in 0..8 {
        let mut children = [0; 4];
        for (index, pid) in children.iter_mut().enumerate() {
            *pid = get(os::spawn(if index % 2 == 0 {
                "probe smp-exit"
            } else {
                "probe smp-fault"
            }));
        }
        for (index, pid) in children.into_iter().enumerate() {
            check(
                get(os::wait(pid)) == if index % 2 == 0 { 29 } else { 134 },
                "concurrent process-wide teardown status",
            );
        }
        check(
            free() == baseline,
            "exact concurrent process/task/frame baseline",
        );
    }
    for _ in 0..4 {
        check(
            get(os::wait(get(os::spawn("probe smp-stale")))) == 142,
            "unmapped stack faults instead of stale TLB access",
        );
        check(free() == baseline, "exact stale-translation child baseline");
    }
    for (index, prior) in before.iter().enumerate().take(count) {
        let info = get(os::cpu_info(index)).unwrap();
        check(
            info.entries > prior.entries
                && info.dispatches > prior.dispatches
                && info.timers > prior.timers,
            "every CPU handles real user entries and local timer preemption",
        );
        if count > 1 {
            check(
                info.ipis > prior.ipis,
                "every CPU handles rendezvous/wakeup IPIs",
            );
        }
        os::println!(
            "probe: cpu={} lapic={} entries={} timers={} ipis={} dispatches={}",
            index,
            info.lapic_id,
            info.entries,
            info.timers,
            info.ipis,
            info.dispatches,
        );
    }
    os::println!("probe: smp independent processes, concurrent exit/fault/reuse, TLB revocation and exact resource baselines OK");
    0
}
