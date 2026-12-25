use super::check;
use core::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use minik_user::{self as os, control as ctl, memory as vm};

static ARRIVED: AtomicUsize = AtomicUsize::new(0);
static START: AtomicUsize = AtomicUsize::new(0);

extern "C" fn demand_thread(address: usize) -> i64 {
    ARRIVED.fetch_add(1, Ordering::SeqCst);
    while START.load(Ordering::SeqCst) == 0 {
        core::hint::spin_loop();
    }
    for page in 0..8 {
        let pointer = (address + page * os::PAGE_SIZE) as *const AtomicU64;
        unsafe { (*pointer).fetch_add(1, Ordering::SeqCst) };
    }
    0
}

fn get<T>(value: os::Result<T>) -> T {
    os::require(value, "memoryprobe")
}

fn pages() -> u64 {
    get(ctl::group_info(0)).pages
}

pub fn run(args: &str) -> i32 {
    let mode = args.split_whitespace().nth(1).unwrap_or("");
    if mode != "memory" {
        let address = get(vm::reserve(2, os::VM_READ | os::VM_WRITE));
        unsafe { (address as *mut u8).write_volatile(7) };
        match mode {
            "memory-ro" => {
                get(vm::protect(address, 2, os::VM_READ));
                unsafe { (address as *mut u8).write_volatile(8) };
            }
            "memory-unmapped" => {
                get(vm::unmap(address, 2));
                unsafe { (address as *const u8).read_volatile() };
            }
            "memory-nx" => {
                let execute: extern "C" fn() = unsafe { core::mem::transmute(address as usize) };
                execute();
            }
            "memory-quota-fault" => {
                let group = args
                    .split_whitespace()
                    .nth(2)
                    .unwrap()
                    .parse::<u64>()
                    .unwrap();
                get(ctl::group_attach(0, group));
                get(ctl::group_limit(
                    group,
                    os::GroupLimits {
                        pages: pages(),
                        ..os::GroupLimits::default()
                    },
                ));
                unsafe { ((address + os::PAGE_SIZE as u64) as *mut u8).write_volatile(9) };
            }
            "memory-unprivileged" => {
                get(ctl::set_identity(1000, 1000));
                check(
                    vm::limit(1024) == Err(os::PERMISSION),
                    "privileged memory limit",
                );
                get(vm::unmap(address, 2));
                return 0;
            }
            _ => return 1,
        }
        os::println!("memory: ERROR fault returned");
        return 1;
    }

    let baseline = pages();
    check(
        vm::reserve(513, os::VM_READ) == Err(os::INVALID),
        "safe default limit",
    );
    get(vm::limit(2048));
    check(
        vm::limit(8193) == Err(os::INVALID),
        "absolute process ceiling enforced",
    );
    let mut descriptors = [0u64; 32];
    for address in &mut descriptors {
        *address = get(vm::reserve(1, os::VM_READ));
    }
    check(
        vm::reserve(1, os::VM_READ) == Err(os::NO_MEMORY),
        "bounded region descriptors",
    );
    check(pages() == baseline, "many untouched regions own no frames");
    let hole = descriptors[7];
    get(vm::unmap(hole, 1));
    descriptors[7] = get(vm::reserve(1, os::VM_READ));
    check(
        descriptors[7] == hole,
        "first-fit reuses the exact region hole",
    );
    for address in descriptors {
        get(vm::unmap(address, 1));
    }
    let entire = get(vm::reserve(2048, os::VM_READ));
    check(
        vm::reserve(1, os::VM_READ) == Err(os::QUOTA),
        "aggregate virtual reservation ceiling",
    );
    get(vm::protect(entire, 2048, os::VM_READ | os::VM_WRITE));
    check(
        pages() == baseline,
        "protect untouched pages consumes no frames",
    );
    get(vm::unmap(entire, 2048));
    let address = get(vm::reserve(768, os::VM_READ | os::VM_WRITE));
    check(pages() == baseline, "untouched reservation owns no frames");
    check(
        vm::limit(512) == Err(os::QUOTA),
        "cannot lower below reservation",
    );
    unsafe { (address as *mut u8).write_volatile(11) };
    let first = pages();
    check(
        first == baseline + 2,
        "first access allocates one page and one shared-root leaf table",
    );
    unsafe { (address as *mut u8).write_volatile(12) };
    check(pages() == first, "repeat access owns no extra frame");
    unsafe { ((address + os::PAGE_SIZE as u64) as *mut u8).write_volatile(13) };
    check(pages() == first + 1, "second access allocates exact page");
    for page in 2..768 {
        unsafe {
            ((address + (page * os::PAGE_SIZE) as u64) as *mut u8)
                .write_volatile((page % 251) as u8)
        };
    }
    check(
        pages() > baseline + 768,
        "dynamic ownership exceeds 512 frames with tables and metadata",
    );
    for page in 2..768 {
        check(
            unsafe { ((address + (page * os::PAGE_SIZE) as u64) as *const u8).read_volatile() }
                == (page % 251) as u8,
            "resident contents",
        );
    }
    get(vm::protect(address, 768, os::VM_READ));
    check(
        unsafe { os::raw_syscall(os::RANDOM_BYTES, address, 1, 0, 0) } == os::INVALID,
        "read-only user copy denied",
    );
    check(
        vm::protect(address, 768, os::VM_READ | os::VM_WRITE | os::VM_EXEC) == Err(os::INVALID),
        "W^X rejected",
    );
    check(
        vm::unmap(address + 1, 768) == Err(os::INVALID),
        "unaligned unmap rejected",
    );
    check(
        vm::unmap(address, usize::MAX) == Err(os::INVALID),
        "overflow unmap rejected",
    );
    get(vm::unmap(address, 768));
    check(pages() == baseline, "unmap recovers exact frames");

    let shared = get(vm::reserve(8, os::VM_READ | os::VM_WRITE));
    let one = get(os::thread::Thread::spawn(demand_thread, shared as usize));
    let two = get(os::thread::Thread::spawn(demand_thread, shared as usize));
    let three = get(os::thread::Thread::spawn(demand_thread, shared as usize));
    while ARRIVED.load(Ordering::SeqCst) != 3 {
        os::yield_now();
    }
    START.store(1, Ordering::SeqCst);
    get(one.join());
    get(two.join());
    get(three.join());
    for page in 0..8 {
        let pointer = (shared + (page * os::PAGE_SIZE) as u64) as *const AtomicU64;
        check(
            unsafe { (*pointer).load(Ordering::SeqCst) } == 3,
            "concurrent first-touch contents",
        );
    }
    check(
        pages() == baseline + 9,
        "racing faults allocate each page exactly once",
    );
    get(vm::unmap(shared, 8));
    check(
        pages() == baseline,
        "demand thread stacks and region recovered",
    );

    let copy = get(vm::reserve(4, os::VM_READ | os::VM_WRITE));
    check(
        unsafe { os::raw_syscall(os::GET_ARGS, copy, 32, 0, 0) } > 0,
        "kernel copy resolves absent buffer",
    );
    check(
        unsafe { (copy as *const u8).read_volatile() } == b'p',
        "copied user bytes",
    );
    get(vm::unmap(copy, 4));
    check(pages() == baseline, "copy pages reclaimed");
    let source = get(vm::reserve(1, os::VM_READ));
    let fd = get(os::open(
        "/tmp/demand-copy",
        os::OPEN_WRITE | os::OPEN_CREATE,
    ));
    check(
        unsafe { os::raw_syscall(os::FD_WRITE, fd, source, 16, 0) } == 16,
        "kernel read resolves absent read-only source",
    );
    get(os::close(fd));
    let mut zeros = [1; 16];
    check(
        get(os::read_file("/tmp/demand-copy", &mut zeros)) == 16 && zeros == [0; 16],
        "kernel read copied zero-filled source",
    );
    get(os::unlink("/tmp/demand-copy"));
    get(vm::unmap(source, 1));
    check(pages() == baseline, "kernel read source reclaimed");
    let readonly = get(vm::reserve(1, os::VM_READ));
    check(
        unsafe { os::raw_syscall(os::RANDOM_BYTES, readonly, 1, 0, 0) } == os::INVALID,
        "untouched read-only destination denied",
    );
    check(
        pages() == baseline,
        "permission failure allocates no frames",
    );
    check(
        unsafe { (readonly as *const u8).read_volatile() } == 0,
        "absent read-only page zero-filled",
    );
    check(
        pages() == baseline + 2,
        "read fault allocates exact page and table",
    );
    get(vm::unmap(readonly, 1));
    let invalid_copy = get(vm::reserve(1, os::VM_READ | os::VM_WRITE));
    check(
        unsafe {
            os::raw_syscall(
                os::RANDOM_BYTES,
                invalid_copy + os::PAGE_SIZE as u64 - 1,
                2,
                0,
                0,
            )
        } == os::INVALID,
        "copy crossing reservation rejected before allocation",
    );
    check(pages() == baseline, "invalid copy allocates no frames");
    get(vm::unmap(invalid_copy, 1));
    let limited = get(vm::reserve(1, os::VM_READ | os::VM_WRITE));
    let limited_free = get(os::runtime::memory_info()).free_frames;
    let owned = get(os::runtime::memory_info()).process_owned_frames;
    // Root usage includes init and sh; query this process's actual owned count.
    let mut own = 0;
    let self_pid = unsafe { os::raw_syscall(os::SELF_PID, 0, 0, 0, 0) } as u64;
    for index in 0..16 {
        if let Some(info) = get(os::runtime::process_info(index)) {
            if info.pid == self_pid {
                own = info.owned_frames;
            }
        }
    }
    check(
        own != 0 && own < owned,
        "published ownership includes all process frames",
    );
    get(vm::limit(own as usize + 1));
    check(
        unsafe { os::raw_syscall(os::RANDOM_BYTES, limited, 1, 0, 0) } == os::NO_MEMORY,
        "process page ceiling rejects first touch atomically",
    );
    check(
        pages() == baseline && get(os::runtime::memory_info()).free_frames == limited_free,
        "process limit rollback",
    );
    get(vm::unmap(limited, 1));
    get(vm::limit(2048));
    check(
        vm::reserve(1, 0) == Err(os::INVALID),
        "unsupported no-access protection rejected",
    );
    check(
        vm::reserve(usize::MAX, os::VM_READ) == Err(os::INVALID),
        "overflow reservation rejected",
    );
    let executable = get(vm::reserve(1, os::VM_READ | os::VM_WRITE));
    unsafe { (executable as *mut u8).write_volatile(0xc3) };
    get(vm::protect(executable, 1, os::VM_READ | os::VM_EXEC));
    let execute: extern "C" fn() = unsafe { core::mem::transmute(executable as usize) };
    execute();
    get(vm::protect(executable, 1, os::VM_READ | os::VM_WRITE));
    get(vm::unmap(executable, 1));
    check(
        pages() == baseline,
        "RX transition preserves data and reclaims exactly",
    );

    let parent = get(ctl::group_create(1));
    let leaf = get(ctl::group_create(parent));
    get(ctl::group_attach(0, leaf));
    let reserved = get(vm::reserve(4, os::VM_READ | os::VM_WRITE));
    let group_baseline = pages();
    let free = get(os::runtime::memory_info()).free_frames;
    // One new leaf table plus the first page fit, but the second page must fail.
    get(ctl::group_limit(
        parent,
        os::GroupLimits {
            pages: group_baseline + 2,
            ..os::GroupLimits::default()
        },
    ));
    let quota_result = unsafe {
        os::raw_syscall(
            os::RANDOM_BYTES,
            reserved + os::PAGE_SIZE as u64 - 128,
            256,
            0,
            0,
        )
    };
    os::println!(
        "memory: quota result={} before={} after={}",
        quota_result,
        group_baseline,
        pages()
    );
    check(quota_result == os::QUOTA, "ancestor quota failure");
    check(
        pages() == group_baseline,
        "copy failure rolls back every page and table",
    );
    check(
        get(os::runtime::memory_info()).free_frames == free,
        "copy failure recovers physical frames",
    );
    get(ctl::group_limit(parent, os::GroupLimits::default()));
    get(vm::unmap(reserved, 4));
    let growing = get(vm::reserve(768, os::VM_READ | os::VM_WRITE));
    get(ctl::group_limit(
        leaf,
        os::GroupLimits {
            pages: 512,
            ..os::GroupLimits::default()
        },
    ));
    let mut touched = 0;
    while pages() < 511 {
        unsafe { ((growing + (touched * os::PAGE_SIZE) as u64) as *mut u8).write_volatile(1) };
        touched += 1;
    }
    let full_free = get(os::runtime::memory_info()).free_frames;
    check(
        unsafe {
            os::raw_syscall(
                os::RANDOM_BYTES,
                growing + (touched * os::PAGE_SIZE) as u64,
                1,
                0,
                0,
            )
        } == os::QUOTA,
        "new ownership record followed by frame quota failure",
    );
    check(
        pages() == 511 && get(os::runtime::memory_info()).free_frames == full_free,
        "ownership metadata growth rollback",
    );
    get(ctl::group_limit(leaf, os::GroupLimits::default()));
    get(vm::unmap(growing, 768));
    check(
        pages() == group_baseline,
        "ownership chunks reclaimed exactly",
    );
    get(ctl::group_attach(0, 1));
    get(ctl::group_remove(leaf));
    get(ctl::group_remove(parent));
    check(pages() == baseline, "hierarchical charge recovery");
    check(
        unsafe { os::raw_syscall(os::RANDOM_BYTES, 0x5000_0000, 1, 0, 0) } == os::INVALID,
        "unreserved copy rejected",
    );
    for child in ["memory-ro", "memory-unmapped", "memory-nx"] {
        let mut command = [0u8; 64];
        command[..6].copy_from_slice(b"probe ");
        command[6..6 + child.len()].copy_from_slice(child.as_bytes());
        let pid = get(os::spawn(
            core::str::from_utf8(&command[..6 + child.len()]).unwrap(),
        ));
        check(
            get(os::wait(pid)) == 142,
            "genuine invalid/protection/quota fault terminated",
        );
        check(pages() == baseline, "fault exit recovers pages");
    }
    let fault_group = get(ctl::group_create(1));
    let mut command = os::buffer::Buffer::<64>::default();
    use core::fmt::Write;
    write!(&mut command, "probe memory-quota-fault {}", fault_group).unwrap();
    let pid = get(os::spawn(command.text()));
    check(get(os::wait(pid)) == 142, "quota page fault terminated");
    get(ctl::group_remove(fault_group));
    check(pages() == baseline, "quota fault exit recovers frames");
    let pid = get(os::spawn("probe memory-unprivileged"));
    check(get(os::wait(pid)) == 0, "unprivileged limit denied");
    check(pages() == baseline, "all child pages recovered");
    get(vm::limit(512));
    os::println!("memory: demand/768-pages/copy/protection/quota/rollback/recovery OK");
    0
}
