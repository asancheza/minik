use super::check;
use core::sync::atomic::{AtomicU32, Ordering::SeqCst};
use minik_user::{
    self as os, control as ctl,
    thread::{self, Thread},
};

static GO: AtomicU32 = AtomicU32::new(0);
static DONE: AtomicU32 = AtomicU32::new(0);
fn get<T>(value: os::Result<T>) -> T {
    os::require(value, "probe: control")
}
fn now() -> u64 {
    unsafe { os::raw_syscall(os::MONOTONIC_MS, 0, 0, 0, 0) as u64 }
}
fn raw(number: u64) -> i64 {
    unsafe { os::raw_syscall(number, 0, 0, 0, 0) }
}
fn info() -> os::GroupInfo {
    get(ctl::group_info(0))
}
fn limits(pages: u64, tasks: u64, cpu_ms: u64) -> os::GroupLimits {
    os::GroupLimits {
        pages,
        tasks,
        cpu_ms,
    }
}
fn free() -> u64 {
    get(os::memory_info()).free_pages
}
fn wait_flag(flag: &AtomicU32) {
    let end = now() + 2000;
    while flag.load(SeqCst) == 0 {
        check(now() < end, "bounded worker wake");
        get(thread::sleep_ms(1));
    }
}
extern "C" fn parked(_: usize) -> i64 {
    while GO.load(SeqCst) == 0 {
        get(thread::sleep_ms(1));
    }
    DONE.store(1, SeqCst);
    91
}
extern "C" fn identity_worker(_: usize) -> i64 {
    wait_flag(&GO);
    check(
        get(ctl::identity()) == os::Identity { uid: 1001, gid: 77 },
        "threads share credentials",
    );
    check(
        ctl::set_identity(0, 0) == Err(os::PERMISSION),
        "worker cannot regain root",
    );
    92
}
fn permissions() {
    check(
        unsafe { os::raw_syscall(os::IDENTITY, 0xffff_ffff_8000_0000, 0, 0, 0) } == os::INVALID,
        "identity output bounds",
    );
    get(os::create("/tmp/permissions", true));
    get(os::create("/tmp/permissions/hidden", true));
    get(os::create("/tmp/permissions/drop", true));
    get(os::create("/tmp/permissions/no-create", true));
    get(os::create("/tmp/permissions/no-search", true));
    for path in [
        "/tmp/permissions/hidden/secret",
        "/tmp/permissions/group",
        "/tmp/permissions/owner",
        "/tmp/permissions/cap",
    ] {
        get(os::create(path, false));
        get(os::write_file(path, b"secret"));
    }
    get(ctl::chmod("/tmp/permissions/hidden", 0o700));
    get(ctl::chmod("/tmp/permissions/no-create", 0o555));
    get(ctl::chmod("/tmp/permissions/no-search", 0o444));
    get(ctl::chown("/tmp/permissions/group", 0, 77));
    get(ctl::chmod("/tmp/permissions/group", 0o640));
    get(ctl::chown("/tmp/permissions/owner", 1001, 77));
    get(ctl::chmod("/tmp/permissions/owner", 0o044));
    get(ctl::chown("/tmp/permissions/drop", 1001, 77));
    get(ctl::chmod("/tmp/permissions/drop", 0o700));
    let cap = get(os::open(
        "/tmp/permissions/cap",
        os::OPEN_READ | os::OPEN_WRITE,
    ));
    get(ctl::chmod("/tmp/permissions/cap", 0));
    check(
        ctl::chmod("/tmp/permissions/cap", 0o1000) == Err(os::INVALID),
        "special modes rejected",
    );
    check(
        ctl::chown("/tmp/permissions/cap", 1 << 32, 0) == Err(os::INVALID),
        "UID overflow rejected",
    );
    check(
        ctl::set_identity(1 << 32, 0) == Err(os::INVALID),
        "identity overflow rejected",
    );
    let worker = get(Thread::spawn(identity_worker, 0));
    get(ctl::set_identity(1001, 77));
    GO.store(1, SeqCst);
    check(get(worker.join()) == 92, "shared worker identity");
    check(
        get(os::wait(get(os::spawn("control id")))) == 0,
        "spawn inherits identity",
    );
    check(
        ctl::set_identity(0, 0) == Err(os::PERMISSION),
        "irreversible drop",
    );
    check(
        ctl::set_identity(1001, 0) == Err(os::PERMISSION),
        "cannot regain group",
    );
    check(
        raw(os::HALT) == os::PERMISSION && raw(os::STORAGE_FLUSH) == os::PERMISSION,
        "global operations privileged",
    );
    check(
        ctl::group_create(1) == Err(os::PERMISSION),
        "group creation privileged",
    );
    check(
        ctl::group_remove(1) == Err(os::PERMISSION),
        "group removal privileged",
    );
    check(
        ctl::group_attach(0, 1) == Err(os::PERMISSION),
        "group reassignment privileged",
    );
    check(
        ctl::group_limit(1, limits(0, 0, 0)) == Err(os::PERMISSION),
        "group limits privileged",
    );
    check(
        ctl::chown("/tmp/permissions/owner", 1001, 77) == Err(os::PERMISSION),
        "chown privileged even same owner",
    );
    check(
        ctl::chmod("/tmp/permissions/cap", 0o777) == Err(os::PERMISSION),
        "cannot chmod another owner",
    );
    let mut buffer = [0; 16];
    check(
        get(os::read(cap, &mut buffer)) == 6 && &buffer[..6] == b"secret",
        "open read capability survives drop/chmod",
    );
    get(os::write_fd(cap, b"!"));
    check(get(ctl::fstat(cap)).mode == 0, "fstat retained capability");
    get(os::close(cap));
    for flags in [
        os::OPEN_READ,
        os::OPEN_WRITE,
        os::OPEN_WRITE | os::OPEN_TRUNCATE,
        os::OPEN_WRITE | os::OPEN_APPEND,
    ] {
        check(
            os::open("/tmp/permissions/cap", flags) == Err(os::PERMISSION),
            "new descriptor checks permissions",
        );
    }
    check(
        os::read_file("/tmp/permissions/hidden/secret", &mut buffer) == Err(os::PERMISSION),
        "compatibility read search",
    );
    check(
        os::write_file("/tmp/permissions/cap", b"no") == Err(os::PERMISSION),
        "compatibility write",
    );
    check(
        os::create("/tmp/permissions/no-create/x", false) == Err(os::PERMISSION),
        "creation parent write",
    );
    check(
        os::create("/tmp/permissions/no-search/x", true) == Err(os::PERMISSION),
        "mkdir parent search",
    );
    check(
        matches!(
            os::read_dir("/tmp/permissions/no-search", 0),
            Err(os::PERMISSION)
        ),
        "list requires search",
    );
    check(
        os::read_file("/tmp/permissions/owner", &mut buffer) == Err(os::PERMISSION),
        "owner class takes precedence",
    );
    check(
        get(os::read_file("/tmp/permissions/group", &mut buffer)) == 6,
        "primary group read",
    );
    check(
        os::open("/tmp/permissions/group", os::OPEN_WRITE) == Err(os::PERMISSION),
        "primary group write denied",
    );
    get(ctl::chmod("/tmp/permissions/owner", 0o600));
    get(os::write_file("/tmp/permissions/owner", b"owner"));
    get(os::create("/tmp/permissions/drop/file", false));
    get(os::create("/tmp/permissions/drop/dir", true));
    let s = get(ctl::stat("/tmp/permissions/drop/file"));
    check(
        (s.uid, s.gid, s.mode) == (1001, 77, 0o644),
        "created owner and mode",
    );
    check(
        get(ctl::stat("/tmp/permissions/drop/dir")).mode == 0o755,
        "created directory mode",
    );
    check(
        os::spawn("echo forbidden") == Err(os::PERMISSION),
        "executable execute permission",
    );
    os::println!("probe: identities, privileged administration, traversal, owner/group/modes, path/FD capabilities OK");
}

fn resources() {
    let parent = get(ctl::group_create(1));
    let leaf = get(ctl::group_create(parent));
    check(
        ctl::group_limit(leaf, limits(0, 0, 101)) == Err(os::INVALID),
        "CPU limit rejects overflow rather than clamping",
    );
    check(
        unsafe { os::raw_syscall(os::GROUP_LIMIT, leaf, 0xffff_ffff_8000_0000, 0, 0) }
            == os::INVALID,
        "limit record bounds",
    );
    check(
        get(ctl::group_info(leaf)).limits.cpu_ms == 0,
        "invalid limit leaves policy unchanged",
    );
    check(
        ctl::group_create(u64::MAX) == Err(os::NO_GROUP),
        "invalid parent handle",
    );
    check(
        ctl::group_remove(1) == Err(os::BUSY),
        "root group cannot be removed",
    );
    get(ctl::group_attach(0, leaf));
    let baseline = info();
    check(
        baseline.tasks == 1 && baseline.processes == 1 && baseline.pages > 16,
        "real process charges",
    );
    let physical = free();
    get(ctl::group_limit(leaf, limits(0, 1, 0)));
    check(
        matches!(Thread::spawn(parked, 0), Err(os::QUOTA)),
        "thread task quota",
    );
    check(
        os::spawn("probe child") == Err(os::QUOTA),
        "spawn task quota",
    );
    check(
        free() == physical && info().pages == baseline.pages && info().tasks == 1,
        "task failure rollback",
    );
    get(ctl::group_limit(leaf, limits(baseline.pages + 10, 0, 0)));
    check(
        matches!(Thread::spawn(parked, 0), Err(os::QUOTA)),
        "partial stack quota rollback",
    );
    check(
        os::allocate_pages(64) == Err(os::QUOTA),
        "partial allocation quota rollback",
    );
    check(
        os::spawn("probe child") == Err(os::QUOTA),
        "partial process load quota rollback",
    );
    check(
        free() == physical && info().pages == baseline.pages && info().tasks == 1,
        "all partial frames and tasks returned",
    );
    get(ctl::group_limit(leaf, limits(0, 2, 0)));
    let worker = get(Thread::spawn(parked, 0));
    let shared = info();
    let delta = physical - free();
    check(
        shared.pages == baseline.pages + delta && (16..=20).contains(&delta),
        "only new worker stack/table frames charged once",
    );
    check(
        shared.tasks == 2 && shared.processes == 1,
        "shared address space task accounting",
    );
    check(
        ctl::group_limit(leaf, limits(0, 1, 0)) == Err(os::QUOTA),
        "limit cannot hide existing usage",
    );
    GO.store(1, SeqCst);
    wait_flag(&DONE);
    get(thread::sleep_ms(10));
    check(
        info().pages == baseline.pages && free() == physical && info().tasks == 2,
        "zombie retains task charge but releases stack",
    );
    check(
        matches!(Thread::spawn(parked, 0), Err(os::QUOTA)),
        "unjoined zombie cannot evade task cap",
    );
    check(
        get(worker.join()) == 91 && info().tasks == 1,
        "join returns task quota",
    );
    let sibling = get(ctl::group_create(parent));
    get(ctl::group_limit(sibling, limits(1, 0, 0)));
    check(
        ctl::group_attach(0, sibling) == Err(os::QUOTA),
        "reassignment preflight",
    );
    check(
        info().handle == leaf && get(ctl::group_info(sibling)).pages == 0,
        "failed move atomic",
    );
    get(ctl::group_limit(sibling, limits(0, 0, 0)));
    get(ctl::group_limit(parent, limits(baseline.pages, 1, 0)));
    get(ctl::group_attach(0, sibling));
    check(
        get(ctl::group_info(parent)).pages == baseline.pages,
        "common ancestor move not double charged",
    );
    check(
        os::allocate_pages(1) == Err(os::QUOTA),
        "ancestor aggregate page cap",
    );
    check(
        matches!(Thread::spawn(parked, 0), Err(os::QUOTA)),
        "ancestor aggregate task cap",
    );
    check(
        os::spawn("probe child") == Err(os::QUOTA),
        "spawn cannot evade ancestor cap",
    );
    get(ctl::group_limit(parent, limits(0, 2, 0)));
    let child = get(os::spawn("probe child"));
    get(thread::sleep_ms(15));
    check(
        info().tasks == 2 && info().processes == 2,
        "unreaped child charged",
    );
    get(ctl::group_attach(child, leaf));
    let child_usage = get(ctl::group_info(leaf));
    check(
        child_usage.tasks == 1 && info().tasks == 1 && get(ctl::group_info(parent)).tasks == 2,
        "sibling branches aggregate",
    );
    get(ctl::group_limit(
        parent,
        limits(baseline.pages + child_usage.pages, 2, 0),
    ));
    check(
        os::allocate_pages(1) == Err(os::QUOTA),
        "sibling memory aggregate cap",
    );
    check(
        os::spawn("probe child") == Err(os::QUOTA),
        "process zombie cannot evade task cap",
    );
    check(
        get(os::wait(child)) == 37 && info().tasks == 1,
        "wait releases process quota",
    );
    check(
        free() == physical && info().pages == baseline.pages,
        "exit/wait page quota and physical baseline",
    );
    get(ctl::group_limit(parent, limits(0, 0, 0)));
    for (mode, expected) in [
        ("probe threads-fault", 134),
        ("probe threads-exit", 29),
        ("probe threads-guard", 142),
    ] {
        let status = get(os::wait(get(os::spawn(mode))));
        check(status == expected, "exact fault or exit status propagated");
        check(
            free() == physical && info().pages == baseline.pages && info().tasks == 1,
            "process-wide fault/exit returns every quota",
        );
    }
    check(
        ctl::group_remove(parent) == Err(os::BUSY) && ctl::group_remove(sibling) == Err(os::BUSY),
        "live groups cannot be removed",
    );
    get(ctl::group_attach(0, 1));
    get(ctl::group_remove(leaf));
    check(
        matches!(ctl::group_info(leaf), Err(os::NO_GROUP)),
        "stale group rejected",
    );
    let replacement = get(ctl::group_create(parent));
    check(replacement != leaf, "no stale-handle reuse");
    check(
        ctl::group_attach(0, leaf) == Err(os::NO_GROUP),
        "stale attach rejected",
    );
    get(ctl::group_remove(replacement));
    get(ctl::group_remove(sibling));
    get(ctl::group_remove(parent));
    let mut handles = [0; 16];
    let mut count = 0;
    loop {
        match ctl::group_create(1) {
            Ok(h) => {
                handles[count] = h;
                count += 1;
            }
            Err(os::GROUP_FULL) => break,
            Err(e) => os::fail("group capacity", e),
        }
    }
    check(count == 15, "all unused group slots reclaimed");
    for h in &handles[..count] {
        get(ctl::group_remove(*h));
    }
    let page = get(os::allocate_pages(1));
    check(
        page as usize == 0x1000_0000 && unsafe { page.read_volatile() } == 0,
        "failed allocation preserves heap cursor and zeroing",
    );
    unsafe { page.write_volatile(91) };
    check(
        unsafe { page.read_volatile() } == 91,
        "successful allocation after rollback",
    );
    os::println!("probe: exact shared frames/tasks, hierarchical caps, rollback/reassignment, zombie/fault/wait release and group handles OK");
}

fn cpu() {
    let group = get(ctl::group_create(1));
    let leaf = get(ctl::group_create(group));
    get(ctl::group_limit(group, limits(0, 0, 10)));
    let child = get(os::spawn("probe groups-burn"));
    get(ctl::group_attach(child, leaf));
    let start = now();
    // This process stays in root while the child consumes its limited group.
    let sibling = get(os::spawn("probe groups-progress"));
    check(
        get(os::wait(sibling)) == 37 && now() - start < 600,
        "unthrottled sibling progresses",
    );
    get(thread::sleep_ms(350));
    let elapsed = now() - start;
    let usage = get(ctl::group_info(group));
    check(
        usage.cpu_total_ms > 0 && usage.cpu_total_ms <= (elapsed / 100 + 2) * 25,
        "timer-enforced CPU budget, including boundary overshoot",
    );
    check(
        get(os::wait(child)) == 0,
        "CPU-bound child completes after replenishment",
    );
    let finished = get(ctl::group_info(group));
    // Separate live snapshots can straddle accounting; compare after the join.
    check(
        get(ctl::group_info(leaf))
            .cpu_total_ms
            .abs_diff(finished.cpu_total_ms)
            <= 1,
        "CPU charged through hierarchy",
    );
    check(
        finished.pages == 0
            && finished.tasks == 0
            && finished.processes == 0
            && finished.cpu_total_ms > 0,
        "throttled child cleanup",
    );
    get(ctl::group_remove(leaf));
    get(ctl::group_remove(group));
    let group = get(ctl::group_create(1));
    let old = info().handle;
    get(ctl::group_attach(0, group));
    get(ctl::group_limit(group, limits(0, 0, 1)));
    let start = now();
    // No ready task in this group: idle timer must replenish and wake it.
    get(thread::sleep_ms(120));
    check(
        now() - start >= 120 && now() - start < 500,
        "idle replenish bounded wake",
    );
    get(ctl::group_attach(0, old));
    get(ctl::group_remove(group));
    os::println!(
        "probe: syscall-free CPU throttling, progressing sibling and bounded idle replenishment OK"
    );
}

pub fn run(args: &str) -> i32 {
    match args.split_whitespace().nth(1).unwrap_or("") {
        "permissions" => permissions(),
        "groups" => resources(),
        "groups-cpu" => cpu(),
        "groups-progress" => {
            get(thread::sleep_ms(100));
            return 37;
        }
        "groups-burn" => {
            get(thread::sleep_ms(150));
            let start = now();
            let before = info().cpu_total_ms;
            unsafe {
                core::arch::asm!("2:", "dec rcx", "jnz 2b", inout("rcx") 100_000_000u64 => _, options(nomem, nostack));
            }
            let elapsed = now() - start;
            let cpu = info().cpu_total_ms - before;
            check(
                cpu >= 20 && elapsed > cpu * 2,
                "no-syscall loop actually throttled",
            );
            os::println!("probe: burn elapsed_ms={} charged_cpu_ms={}", elapsed, cpu);
        }
        _ => return 2,
    }
    0
}
