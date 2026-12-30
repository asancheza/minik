#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);
#[path = "../benchprobe.rs"]
mod bench_tests;
#[path = "../controlprobe.rs"]
mod control_tests;
#[path = "../diskprobe.rs"]
mod disk_tests;
#[path = "../filetoolsprobe.rs"]
mod filetools_tests;
#[path = "../fpuprobe.rs"]
mod fpu_tests;
#[path = "../fsprobe.rs"]
mod fs_tests;
#[path = "../ioprobe.rs"]
mod io_tests;
#[path = "../jailprobe.rs"]
mod jail_tests;
#[path = "../lockprobe.rs"]
mod lock_tests;
#[path = "../memoryprobe.rs"]
mod memory_tests;
#[path = "../runtimeprobe.rs"]
mod runtime_tests;
#[path = "../appruntimeprobe.rs"]
mod app_runtime_tests;
#[path = "../shellterminalprobe.rs"]
mod shellterminal_tests;
#[path = "../smpprobe.rs"]
mod smp_tests;
#[path = "../threadprobe.rs"]
mod thread_tests;
#[path = "../requestprobe.rs"]
mod request_tests;
#[path = "../schedulingprobe.rs"]
mod scheduling_tests;

fn main() -> i32 {
    let mut buffer = [0; os::MAX_ARGS];
    let args = os::require(os::args(&mut buffer), "probe: args");
    if args.split_whitespace().nth(1).is_some_and(|mode| mode.starts_with("scheduling")) {
        return scheduling_tests::run(args);
    }
    if args.split_whitespace().nth(1).is_some_and(|s| s.starts_with("app-runtime")) {
        return app_runtime_tests::run(args);
    }
    if args
        .split_whitespace()
        .nth(1)
        .is_some_and(|mode| mode.starts_with("memory"))
    {
        return memory_tests::run(args);
    }
    if args
        .split_ascii_whitespace()
        .nth(1)
        .is_some_and(|s| s.starts_with("shellterm-"))
    {
        return shellterminal_tests::run(args);
    }
    if args
        .split_whitespace()
        .nth(1)
        .is_some_and(|mode| mode.starts_with("fpu"))
    {
        return fpu_tests::run(args);
    }
    if args
        .split_whitespace()
        .nth(1)
        .is_some_and(|mode| mode.starts_with("bench-"))
    {
        return bench_tests::run(args);
    }
    if args
        .split_whitespace()
        .nth(1)
        .is_some_and(|mode| mode.starts_with("jail"))
    {
        return jail_tests::run(args);
    }
    if args
        .split_whitespace()
        .nth(1)
        .is_some_and(|mode| mode.starts_with("fs-"))
    {
        return fs_tests::run(args);
    }
    if args
        .split_whitespace()
        .nth(1)
        .is_some_and(|s| s.starts_with("runtime"))
    {
        return runtime_tests::run(args);
    }
    if args
        .split_whitespace()
        .nth(1)
        .is_some_and(|mode| mode.starts_with("smp"))
    {
        return smp_tests::run(args);
    }
    if args
        .split_whitespace()
        .nth(1)
        .is_some_and(|mode| mode.starts_with("locks"))
    {
        return lock_tests::run(args);
    }
    if args
        .split_whitespace()
        .nth(1)
        .is_some_and(|mode| mode.starts_with("disk-"))
    {
        return disk_tests::run(args);
    }
    if args
        .split_whitespace()
        .nth(1)
        .is_some_and(|mode| mode.starts_with("permissions") || mode.starts_with("groups"))
    {
        return control_tests::run(args);
    }
    if args
        .split_whitespace()
        .nth(1)
        .is_some_and(|mode| mode.starts_with("threads"))
    {
        return thread_tests::run(args);
    }
    if args
        .split_whitespace()
        .nth(1)
        .is_some_and(|mode| mode.starts_with("io"))
    {
        return io_tests::run(args);
    }
    match args.split_whitespace().nth(1) {
        Some("request-workers") => return request_tests::run(),
        Some("linux") => {
            for number in [1u64, 60, 0x0200_0001] {
                let result: i64;
                unsafe {
                    core::arch::asm!(
                        "syscall",
                        inlateout("rax") number => result,
                        lateout("rcx") _, lateout("r11") _,
                        options(nostack),
                    );
                }
                check(result == os::INVALID, "native process rejects foreign SYSCALL");
            }
            for pointer in [0, u64::MAX, 0xffff_ffff_8000_0000] {
                check(
                    unsafe { os::raw_syscall(os::LINUX_SPAWN, pointer, 0, 0, 0) } == os::INVALID,
                    "Linux spawn checked request",
                );
            }
            let request = os::SpawnVector::default();
            for (b, c, d) in [(1, 0, 0), (0, 1, 0), (0, 0, 1)] {
                check(
                    unsafe { os::raw_syscall(
                        os::LINUX_SPAWN, &request as *const _ as u64, b, c, d,
                    ) } == os::INVALID,
                    "Linux spawn reserved arguments",
                );
            }
            os::println!("linux-probe: checked request and reserved arguments OK");
            return 0;
        }
        Some("usb") => {
            let mut info = os::UsbControllerInfo::default();
            for (a, b, c, d) in [
                (&mut info as *mut _ as u64, 1, 0, 0),
                (&mut info as *mut _ as u64, 0, 1, 0),
                (&mut info as *mut _ as u64, 0, 0, 1),
            ] {
                check(
                    unsafe { os::raw_syscall(os::USB_CONTROLLER_INFO, a, b, c, d) } == os::INVALID,
                    "USB controller reserved arguments",
                );
            }
            check(
                unsafe { os::raw_syscall(os::USB_DEVICE_INFO, os::USB_MAX_DEVICES as u64, 0, 0, 0) } == os::INVALID,
                "USB inventory bound",
            );
            match os::usb::info() {
                Ok(info) => {
                    for pointer in [0, 0x400000, 0xffff_ffff_8000_0000] {
                        check(
                            unsafe { os::raw_syscall(os::USB_CONTROLLER_INFO, pointer, 0, 0, 0) } == os::INVALID,
                            "USB controller checked output",
                        );
                        if info.devices != 0 {
                            check(
                                unsafe { os::raw_syscall(os::USB_DEVICE_INFO, 0, pointer, 0, 0) } == os::INVALID,
                                "USB device checked output",
                            );
                        }
                    }
                    check(os::usb::device(info.devices as usize).is_ok_and(|value| value.is_none()), "USB inventory end");
                    os::println!("usb-probe: checked copies, arguments and inventory bounds OK");
                }
                Err(error) => {
                    os::println!("usb-probe: controller unavailable error={error}; arguments and bounds OK");
                }
            }
            return 0;
        }
        Some("irq") => {
            let bad = unsafe { os::raw_syscall(os::DEVICE_IRQ_INFO, 0, 0, 0, 0) };
            let readonly = unsafe { os::raw_syscall(os::DEVICE_IRQ_INFO, 0x400000, 0, 0, 0) };
            let mut info = os::DeviceIrqInfo::default();
            let extra = unsafe {
                os::raw_syscall(os::DEVICE_IRQ_INFO, &mut info as *mut _ as u64, 1, 0, 0)
            };
            check(
                [bad, readonly, extra] == [os::INVALID; 3],
                "IRQ pointer/argument bounds",
            );
            let info = os::require(os::runtime::device_irq_info(), "probe: IRQ diagnostics");
            os::println!(
                "irq: network-line={} disk-line={} network={} disk={} spurious={} halt-wakes={} early-polls={} network-status={} disk-status={}",
                info.network_line, info.disk_line, info.network_irqs, info.disk_irqs,
                info.spurious, info.halt_wakes, info.early_polls,
                info.network_status, info.disk_status
            );
            return 0;
        }
        Some("filetools") => return filetools_tests::run(),
        Some("filetools-expanded") => return filetools_tests::expanded(),
        Some("games") => return os::games::probe::run(),
        Some("child") => return 37,
        Some("orphan") => {
            os::require(os::spawn("probe child"), "probe: orphan child");
            return 0;
        }
        Some("security") => {
            let time = unsafe { os::raw_syscall(os::UNIX_TIME, 0, 0, 0, 0) };
            let mut first = [0u8; 32];
            let mut second = [0u8; 32];
            let random = |data: &mut [u8]| unsafe {
                os::raw_syscall(
                    os::RANDOM_BYTES,
                    data.as_mut_ptr() as u64,
                    data.len() as u64,
                    0,
                    0,
                )
            };
            let a = random(&mut first);
            let b = random(&mut second);
            if a == os::UNAVAILABLE || b == os::UNAVAILABLE {
                os::println!("probe: entropy unavailable");
                return 0;
            }
            check(a == 32 && b == 32 && first != second, "entropy service");
            let bad = unsafe { os::raw_syscall(os::RANDOM_BYTES, 0xffff_ffff_8000_0000, 32, 0, 0) };
            let readonly = unsafe { os::raw_syscall(os::RANDOM_BYTES, 0x400000, 32, 0, 0) };
            let empty = unsafe { os::raw_syscall(os::RANDOM_BYTES, 0, 0, 0, 0) };
            let large = unsafe { os::raw_syscall(os::RANDOM_BYTES, 0, 257, 0, 0) };
            check(
                [bad, readonly, empty, large] == [os::INVALID; 4],
                "entropy bounds",
            );
            if time < 0 {
                os::println!("probe: UTC clock unavailable ({})", time);
            } else {
                os::println!("probe: UTC {} entropy and pointer bounds OK", time);
            }
            return 0;
        }
        Some("storage-write") => return storage(true),
        Some("storage-read") => return storage(false),
        _ => {}
    }

    os::require(os::write(b""), "probe: empty write");
    let bad_write = unsafe { os::raw_syscall(os::WRITE, 0xffff_ffff_8000_0000, 16, 0, 0) };
    let overflow = unsafe { os::raw_syscall(os::WRITE, u64::MAX - 4, 16, 0, 0) };
    let read_only = unsafe { os::raw_syscall(os::GET_ARGS, 0x400000, os::MAX_ARGS as u64, 0, 0) };
    let bad_number = unsafe { os::raw_syscall(u64::MAX, 0, 0, 0, 0) };
    if [bad_write, overflow, read_only, bad_number] != [os::INVALID; 4] {
        os::println!(
            "probe: FAILED: {} {} {} {}",
            bad_write,
            overflow,
            read_only,
            bad_number
        );
        return 1;
    }
    os::println!("probe: invalid pointers, read-only pages and unknown syscalls rejected");

    let baseline = os::require(os::memory_info(), "probe: memory").free_pages;
    let mut children = [0; 16];
    let mut count = 0;
    loop {
        match os::spawn("probe child") {
            Ok(pid) => {
                check(count < children.len(), "unbounded process slots");
                children[count] = pid;
                count += 1;
            }
            Err(os::NO_PROCESS) => break,
            Err(error) => os::fail("probe: spawn", error),
        }
    }
    check(count > 1, "concurrent children");
    for &pid in &children[..count] {
        check(
            os::require(os::wait(pid), "probe: wait") == 37,
            "child exit status",
        );
        check(
            os::wait(pid) == Err(os::NO_PROCESS),
            "reaped child rejected",
        );
    }
    let pid = os::require(os::spawn("probe orphan"), "probe: spawn orphan");
    check(
        os::require(os::wait(pid), "probe: wait orphan") == 0,
        "orphan parent status",
    );
    // Waiting for a direct child does not wait for its reparented descendants.
    let deadline = unsafe { os::raw_syscall(os::MONOTONIC_MS, 0, 0, 0, 0) } + 1000;
    while os::require(os::memory_info(), "probe: memory").free_pages != baseline {
        check(
            unsafe { os::raw_syscall(os::MONOTONIC_MS, 0, 0, 0, 0) } < deadline,
            "child and orphan page reclamation",
        );
        os::require(os::thread::sleep_ms(1), "probe: orphan cleanup wait");
    }
    os::println!("probe: process capacity, exit status, wait and orphan reclamation OK");

    let page = os::require(os::allocate_pages(1), "probe: allocate");
    let boundary =
        unsafe { os::raw_syscall(os::WRITE, page as u64 + os::PAGE_SIZE as u64 - 8, 16, 0, 0) };
    check(boundary == os::INVALID, "unmapped buffer boundary");
    let mut pages = 1;
    loop {
        match os::allocate_pages(1) {
            Ok(_) => {
                pages += 1;
                check(pages < 512, "per-process page limit");
            }
            Err(os::NO_MEMORY) => break,
            Err(error) => os::fail("probe: allocate", error),
        }
    }
    check(pages > 64, "user allocation capacity");
    os::println!("probe: page boundaries and allocation exhaustion OK");
    0
}

fn storage(write: bool) -> i32 {
    let path = "/data/demo/pattern";
    let mut expected = [0; os::FILE_CAPACITY];
    for (index, byte) in expected.iter_mut().enumerate() {
        *byte = (index % 251) as u8;
    }
    if write {
        os::require(os::create(path, false), "probe: storage create");
        os::require(os::write_file(path, &expected), "probe: storage full write");
        let oversized = [0; os::FILE_CAPACITY + 1];
        check(
            os::write_file(path, &oversized) == Err(os::TOO_LARGE),
            "oversized storage write",
        );
        os::require(os::write_file(path, b"x"), "probe: storage truncate");
        let mut output = [0; os::FILE_CAPACITY];
        check(
            os::require(os::read_file(path, &mut output), "probe: storage read") == 1
                && output[0] == b'x',
            "storage truncation",
        );
        os::require(os::write_file(path, &[]), "probe: storage empty write");
        check(
            os::require(
                os::read_file(path, &mut output),
                "probe: storage empty read",
            ) == 0,
            "storage empty file",
        );
        os::require(os::write_file(path, &expected), "probe: storage restore");
    }
    let mut output = [0; os::FILE_CAPACITY];
    check(
        os::require(os::read_file(path, &mut output), "probe: storage read") == expected.len()
            && output == expected,
        "exact persisted binary bytes",
    );
    let mut prefix = [0; 17];
    check(
        os::require(os::read_file(path, &mut prefix), "probe: storage prefix") == prefix.len()
            && prefix == expected[..17],
        "storage short read",
    );
    let bad_info = unsafe { os::raw_syscall(os::STORAGE_INFO, u64::MAX, 0, 0, 0) };
    check(bad_info == os::INVALID, "storage info pointer validation");
    os::println!("probe: exact 4096-byte persistent pattern OK");
    0
}

fn check(condition: bool, message: &str) {
    if !condition {
        os::println!("probe: FAILED: {}", message);
        os::exit(1);
    }
}
