use core::fmt::Write;
use minik_user::{self as os, control as ctl, runtime};

extern "C" fn entry_thread(_: usize) -> i64 {
    9
}

fn check(ok: bool, message: &str) {
    if !ok {
        os::println!("jail: FAILED: {}", message);
        os::exit(1);
    }
}

pub fn run(args: &str) -> i32 {
    let mode = args.split_whitespace().nth(1).unwrap_or("");
    if mode == "jail-global-progress" {
        os::require(os::jail_enter("/", 1001, 77), "jail: global progress enter");
        os::require(os::chdir("./tmp"), "jail: global progress chdir");
        let mut cwd = [0; os::MAX_PATH];
        check(
            os::require(os::getcwd(&mut cwd), "jail: global progress cwd") == "/tmp",
            "global progress cwd",
        );
        let fd = os::require(
            os::open("/bin/../etc/motd", os::OPEN_READ),
            "jail: global progress open",
        );
        check(
            os::require(os::read(fd, &mut [0; 1]), "jail: global progress read") == 1,
            "global progress read",
        );
        os::require(os::close(fd), "jail: global progress close");
        os::println!("jail: global-root RAM paths remain independent");
        return 0;
    }
    if mode == "jail-ram-child" {
        let mut cwd = [0; os::MAX_PATH];
        check(
            os::require(os::getcwd(&mut cwd), "jail: progress child cwd") == "/jail-progress",
            "progress child cwd",
        );
        let fd = os::require(
            os::open("/probe", os::OPEN_READ),
            "jail: progress child open",
        );
        let mut magic = [0; 4];
        check(
            os::require(os::read(fd, &mut magic), "jail: progress child read") == 4
                && &magic == b"\x7fELF",
            "progress child executable bytes",
        );
        os::require(os::close(fd), "jail: progress child close");
        return 0;
    }
    if mode == "jail-ram-progress" {
        os::require(os::jail_enter("/bin", 1001, 77), "jail: progress enter");
        let mut cwd = [0; os::MAX_PATH];
        check(
            os::require(os::getcwd(&mut cwd), "jail: progress root cwd") == "/",
            "progress root cwd",
        );
        os::require(os::create("jail-progress", true), "jail: progress mkdir");
        os::require(os::chdir("./jail-progress"), "jail: progress chdir");
        os::require(os::create("file", false), "jail: progress create");
        os::require(os::write_file("file", b"RAM"), "jail: progress write");
        let fd = os::require(os::open("./file", os::OPEN_READ), "jail: progress open");
        let mut data = [0; 3];
        check(
            os::require(os::read(fd, &mut data), "jail: progress read") == 3 && &data == b"RAM",
            "progress exact RAM bytes",
        );
        os::require(os::close(fd), "jail: progress close");
        check(
            os::require(ctl::stat("./file"), "jail: progress stat").size == 3,
            "progress stat size",
        );
        os::require(
            os::rename("file", "../jail-progress/moved"),
            "jail: progress rename",
        );
        os::require(os::unlink("./moved"), "jail: progress unlink");
        check(
            os::require(os::getcwd(&mut cwd), "jail: progress cwd") == "/jail-progress",
            "progress relative cwd",
        );
        let child = os::require(os::spawn("../probe jail-ram-child"), "jail: progress spawn");
        check(
            os::require(os::wait(child), "jail: progress wait") == 0,
            "progress child status",
        );
        os::require(os::chdir(".."), "jail: progress root chdir");
        os::require(os::unlink("jail-progress"), "jail: progress cleanup");
        os::println!(
            "jail: independent RAM-root/open/read/stat/rename/unlink/getcwd/spawn progress"
        );
        return 0;
    }
    if mode == "jail-cleanup" {
        os::require(os::unlink("/tmp/jail-secret"), "jail: host cleanup");
        os::println!("jail: host cleanup OK");
        return 0;
    }
    if mode == "jail-peer-hold" {
        let root = args.split_whitespace().nth(2).unwrap_or("/bin");
        os::require(os::jail_enter(root, 1001, 77), "jail: peer enter");
        os::require(os::create("/jail-ready", false), "jail: peer ready");
        loop {
            os::require(os::thread::sleep_ms(1000), "jail: peer sleep");
        }
    }
    if mode == "jail-peers" {
        let root = args.split_whitespace().nth(2).unwrap_or("/bin");
        let mut command = os::buffer::Buffer::<256>::default();
        write!(command, "{root}/probe jail-peer-hold {root}").expect("bounded jail command");
        let peer = os::require(os::spawn(command.text()), "jail: peer spawn");
        let mut ready = os::buffer::Buffer::<256>::default();
        write!(ready, "{root}/jail-ready").expect("bounded jail path");
        let deadline = os::require(os::monotonic_ms(), "jail: time") + 5000;
        loop {
            match ctl::stat(ready.text()) {
                Ok(_) => break,
                Err(os::NOT_FOUND) => {}
                Err(error) => os::fail("jail: peer readiness", error),
            }
            check(
                os::require(os::monotonic_ms(), "jail: time") < deadline,
                "peer readiness timeout",
            );
            os::require(os::thread::sleep_ms(1), "jail: readiness sleep");
        }
        command.clear();
        write!(command, "{root}/probe jail {root} {peer}").expect("bounded jail command");
        let child = os::require(os::spawn(command.text()), "jail: peer test spawn");
        check(
            os::require(os::wait(child), "jail: peer test wait") == 0,
            "peer visibility test",
        );
        os::require(runtime::kill(peer), "jail: host peer kill");
        check(
            os::require(os::wait(peer), "jail: host peer wait") == 137,
            "host kill cleanup",
        );
        os::require(os::unlink(ready.text()), "jail: peer cleanup");
        os::println!("jail: same-UID peers hidden and host retirement OK");
        return 0;
    }
    if mode == "jail-child" {
        check(
            os::require(os::jail_info(), "jail: child info").handle != 0,
            "child membership",
        );
        check(
            os::require(ctl::identity(), "jail: child identity").uid == 1001,
            "child identity",
        );
        let mut cwd = [0; os::MAX_PATH];
        check(
            os::require(os::getcwd(&mut cwd), "jail: child cwd") == "/nested",
            "child cwd",
        );
        check(
            matches!(ctl::stat("/etc/motd"), Err(os::NOT_FOUND)),
            "child namespace",
        );
        check(
            matches!(os::Socket::new(os::UDP), Err(os::PERMISSION)),
            "child network",
        );
        return 37;
    }
    if mode == "jail-quota" {
        check(
            os::require(os::jail_info(), "jail: quota info").handle != 0,
            "quota membership",
        );
        check(
            os::spawn("/probe child") == Err(os::QUOTA),
            "inherited task quota",
        );
        os::println!("jail: inherited quota OK");
        return 0;
    }
    let root = args.split_whitespace().nth(2).unwrap_or("/bin");
    check(
        os::jail_enter(root, 0, 77) == Err(os::INVALID),
        "root identity rejected",
    );
    check(
        os::jail_enter(root, 1001, 0) == Err(os::INVALID),
        "root group rejected",
    );
    check(
        os::jail_enter("/etc/motd", 1001, 77) == Err(os::NOT_DIR),
        "file root rejected",
    );
    check(
        os::jail_enter("/missing", 1001, 77) == Err(os::NOT_FOUND),
        "missing root rejected",
    );
    check(
        unsafe { os::raw_syscall(os::JAIL_ENTER, u64::MAX, 1, 1001, 77) } == os::INVALID,
        "entry pointer",
    );
    let child = os::require(os::spawn("probe child"), "jail: pre-entry child");
    check(
        os::jail_enter(root, 1001, 77) == Err(os::BUSY),
        "existing child rejected",
    );
    check(
        os::require(os::wait(child), "jail: pre-entry wait") == 37,
        "entry rollback child",
    );
    check(
        os::require(os::jail_info(), "jail: host info").handle == 0,
        "entry rollback membership",
    );
    let thread = os::require(
        os::thread::Thread::spawn(entry_thread, 0),
        "jail: entry thread",
    );
    check(
        os::jail_enter(root, 1001, 77) == Err(os::BUSY),
        "existing thread rejected",
    );
    check(
        os::require(thread.join(), "jail: entry join") == 9,
        "entry rollback thread",
    );
    let group = os::require(ctl::group_info(0), "jail: host group").handle;
    let mut outside = 0;
    for i in 0..16 {
        let Some(info) = os::require(os::process_info(i), "jail: host process") else {
            break;
        };
        if info.pid != 1 {
            outside = info.pid;
            break;
        }
    }
    if let Some(peer) = args.split_whitespace().nth(3) {
        outside = peer
            .parse()
            .unwrap_or_else(|_| os::fail("jail: peer PID", os::INVALID));
    }
    check(outside != 0, "outside process fixture");
    match os::create("/tmp/jail-secret", false) {
        Ok(()) | Err(os::EXISTS) => {}
        Err(error) => os::fail("jail: secret", error),
    }
    os::require(
        os::write_file("/tmp/jail-secret", b"outside-secret"),
        "jail: secret data",
    );
    let fd = os::require(
        os::open("/tmp/jail-secret", os::OPEN_READ),
        "jail: outside fd",
    );
    let pair = os::require(os::pipe(), "jail: outside pipe");
    os::require(os::dup2(fd, 0), "jail: outside stdin");
    os::require(os::dup2(pair[1], 1), "jail: outside stdout");
    let socket = unsafe { os::raw_syscall(os::SOCKET, os::UDP, 0, 0, 0) };
    check(socket >= 0 || socket == os::UNAVAILABLE, "pre-entry socket");
    os::require(os::jail_enter(root, 1001, 77), "jail: enter");
    let membership = os::require(os::jail_info(), "jail: info");
    check(
        membership.handle != 0 && membership.network == 0,
        "bounded membership",
    );
    check(
        unsafe { os::raw_syscall(os::JAIL_INFO, u64::MAX, 0, 0, 0) } == os::INVALID
            && unsafe { os::raw_syscall(os::JAIL_INFO, 0, 1, 0, 0) } == os::INVALID,
        "membership ABI validation",
    );
    check(
        os::require(ctl::identity(), "jail: identity") == os::Identity { uid: 1001, gid: 77 },
        "identity drop",
    );
    check(
        ctl::set_identity(0, 0) == Err(os::PERMISSION),
        "identity escape",
    );
    check(
        os::jail_enter("/", 1001, 77) == Err(os::PERMISSION),
        "nested entry rejected",
    );
    for standard in 0..3 {
        check(
            os::require(os::is_console(standard), "jail: console"),
            "fresh console",
        );
    }
    let mut byte = [0];
    for stale in [fd, pair[0], pair[1]] {
        check(
            os::read(stale, &mut byte) == Err(os::BAD_FD),
            "inherited fd removed",
        );
    }
    check(
        matches!(ctl::fstat(0), Err(os::INVALID)),
        "outside stdin removed",
    );
    let mut cwd = [0; os::MAX_PATH];
    check(
        os::require(os::getcwd(&mut cwd), "jail: cwd") == "/",
        "root cwd",
    );
    check(os::getcwd(&mut []) == Err(os::TOO_LARGE), "cwd capacity");
    let node = os::require(ctl::stat("/"), "jail: root stat").node;
    for path in ["..", "../..", "/../../.", "./.."] {
        check(
            os::require(ctl::stat(path), "jail: dot root").node == node,
            "root clamp",
        );
    }
    for path in ["/etc/motd", "../../etc/motd", "/tmp/jail-secret"] {
        check(
            matches!(ctl::stat(path), Err(os::NOT_FOUND)),
            "outside paths hidden",
        );
        check(
            os::open(path, os::OPEN_READ) == Err(os::NOT_FOUND)
                && os::read_file(path, &mut byte) == Err(os::NOT_FOUND)
                && os::write_file(path, b"x") == Err(os::NOT_FOUND)
                && os::unlink(path) == Err(os::NOT_FOUND),
            "outside operations hidden",
        );
    }
    check(
        os::spawn("probe child") == Err(os::NOT_FOUND),
        "bare executable search rooted",
    );
    check(
        os::spawn_io("/probe child", [fd, 1, 2]) == Err(os::BAD_FD),
        "stale stdio rejected on spawn",
    );
    check(
        ctl::chown("/", 0, 0) == Err(os::PERMISSION)
            && ctl::chmod("/", 0o777) == Err(os::PERMISSION),
        "root ownership not inherited",
    );
    check(os::unlink("/") == Err(os::BUSY), "root unlink");
    check(os::rename("/", "/moved") == Err(os::BUSY), "root rename");
    os::require(os::create("nested", true), "jail: mkdir");
    os::require(os::chdir("./nested"), "jail: chdir");
    check(
        os::require(os::getcwd(&mut cwd), "jail: nested cwd") == "/nested",
        "relative cwd",
    );
    os::require(os::create("file", false), "jail: create");
    os::require(os::write_file("../nested/file", b"inside"), "jail: write");
    os::require(os::rename("file", "/nested/moved"), "jail: rename");
    check(
        os::rename("moved", "../../etc/motd") == Err(os::NOT_FOUND)
            && os::create("../../etc/motd", false) == Err(os::NOT_FOUND),
        "destination escape",
    );
    os::require(
        os::create("../../../clamped", false),
        "jail: clamped create",
    );
    check(
        os::require(ctl::stat("/clamped"), "jail: clamped stat").uid == 1001,
        "clamped destination ownership",
    );
    os::require(os::unlink("/clamped"), "jail: clamped cleanup");
    let file = os::require(os::open("./moved", os::OPEN_READ), "jail: open");
    let mut data = [0; 6];
    check(
        os::require(os::read(file, &mut data), "jail: read") == 6 && &data == b"inside",
        "inside fd",
    );
    os::require(os::close(file), "jail: close");
    let child = os::require(os::spawn("/probe jail-child"), "jail: spawn");
    check(
        os::require(os::wait(child), "jail: wait") == 37,
        "descendant inheritance",
    );
    let child = os::require(
        os::spawn_io("../probe jail-child", [0, 1, 2]),
        "jail: relative spawn",
    );
    check(
        os::require(os::wait(child), "jail: relative wait") == 37,
        "relative exec and stdio inheritance",
    );
    check(
        runtime::kill(outside) == Err(os::PERMISSION),
        "outside kill denied",
    );
    let mut count = 0;
    for i in 0..16 {
        let Some(info) = os::require(os::process_info(i), "jail: processes") else {
            break;
        };
        check(
            info.pid != 1 && info.pid != outside && info.parent != outside,
            "process visibility",
        );
        count += 1;
    }
    check(count == 1, "only this jail visible after descendant reap");
    for i in 0..16 {
        let Some(info) = os::require(runtime::process_info(i), "jail: runtime processes") else {
            break;
        };
        check(
            info.uid == 1001 && info.pid != outside && info.parent != outside,
            "runtime visibility",
        );
    }
    check(
        ctl::group_attach(0, 1) == Err(os::PERMISSION),
        "quota escape",
    );
    check(
        ctl::group_remove(group) == Err(os::PERMISSION),
        "quota admin",
    );
    check(
        matches!(ctl::group_info(0), Err(os::PERMISSION)),
        "group metadata hidden",
    );
    for number in [
        os::MEMORY_INFO,
        os::CPU_INFO,
        os::RUNTIME_CPU_INFO,
        os::RUNTIME_MEMORY_INFO,
        os::STORAGE_INFO,
        os::BLOCK_CACHE_INFO,
        os::CONSOLE_OWNER,
        os::NETWORK_INFO,
        os::NETWORK_CONFIG,
        os::NETWORK_LEASE,
        os::ARP_INFO,
        os::PING,
        os::SOCKET,
        os::SOCKET_BIND,
        os::SOCKET_CONNECT,
        os::SOCKET_SEND,
        os::SOCKET_RECV,
        os::SOCKET_CLOSE,
        os::SOCKET_LISTEN,
        os::SOCKET_ACCEPT,
        os::SOCKET_LOCAL,
        os::SOCKET_DIAGNOSTICS,
        os::HALT,
        os::STORAGE_FLUSH,
    ] {
        check(
            unsafe { os::raw_syscall(number, 0, 0, 0, 0) } == os::PERMISSION,
            "global/network denial",
        );
    }
    os::require(os::unlink("moved"), "jail: unlink");
    os::require(os::chdir("/../../../"), "jail: clamp chdir");
    os::require(os::unlink("nested"), "jail: rmdir");
    os::println!("jail: escape/FD/identity/visibility/descendants/cleanup OK");
    0
}
