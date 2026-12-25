use super::check;
use minik_user::{self as os, runtime};

fn get<T>(value: os::Result<T>) -> T {
    os::require(value, "runtimeprobe")
}

extern "C" fn spin_thread(_: usize) -> i64 {
    loop {
        core::hint::spin_loop();
    }
}

extern "C" fn delayed_write(fd: usize) -> i64 {
    get(os::thread::sleep_ms(60));
    get(os::write_fd(fd as u64, b"L"));
    0
}

pub fn run(args: &str) -> i32 {
    match args.split_whitespace().nth(1).unwrap_or("") {
        "runtime-spin" => loop {
            core::hint::spin_loop();
        },
        "runtime-cwd-child" => {
            get(os::chdir("/tmp/runtime-cwd"));
            get(os::create("ready", false));
            loop {
                core::hint::spin_loop();
            }
        }
        "runtime-thread" => {
            let thread = get(os::thread::Thread::spawn(spin_thread, 0));
            get(thread.join());
            os::println!("runtime: ERROR killed join returned");
            return 1;
        }
        "runtime-latency" => {
            let pair = get(os::pipe());
            let writer = get(os::thread::Thread::spawn(delayed_write, pair[1] as usize));
            get(os::read(pair[0], &mut [0; 1]));
            get(writer.join());
            get(os::thread::sleep_ms(500));
            return 0;
        }
        "runtime-console" => {
            os::println!("runtime: console waiting");
            get(os::read(0, &mut [0; 1]));
            os::println!("runtime: ERROR killed console returned");
            return 1;
        }
        "runtime-pipe" => {
            let pair = get(os::pipe());
            os::println!("runtime: pipe waiting");
            get(os::read(pair[0], &mut [0; 1]));
            os::println!("runtime: ERROR killed pipe returned");
            return 1;
        }
        "runtime-tcp" => {
            let s = get(os::Socket::new(os::TCP));
            get(s.connect(os::SocketAddress::new([10, 0, 2, 2], 19991), 5000));
            os::println!("runtime: socket waiting");
            let _ = s.recv(&mut [0; 1], 5000);
            os::println!("runtime: ERROR killed socket returned");
            return 1;
        }
        "runtime-disk-child" => {
            let fd = get(os::open("/data/runtime", os::OPEN_WRITE));
            os::println!("runtime: disk waiting");
            get(os::write_fd(fd, b"drain safely"));
            os::println!("runtime: ERROR killed disk returned");
            return 1;
        }
        "runtime-disk" => {
            let pid = get(os::spawn("probe runtime-disk-child"));
            get(os::thread::sleep_ms(200));
            get(runtime::kill(pid));
            os::println!("runtime: disk kill accepted");
            check(get(os::wait(pid)) == 137, "disk drain exit");
            os::println!("runtime: disk drain reaped");
            return 0;
        }
        "runtime-nested" => {
            let pid = get(os::spawn("probe runtime-reader"));
            check(get(os::wait(pid)) == 0, "foreground descendant");
            return 0;
        }
        "runtime-background" => {
            let pid = get(os::spawn("probe runtime-console"));
            get(os::wait(pid));
            os::println!("runtime: ERROR background descendant read console");
            return 1;
        }
        "runtime-reader" => {
            check(
                runtime::console_owner(0) == Err(os::PERMISSION),
                "descendant cannot steal controller",
            );
            os::println!("runtime: nested input waiting");
            let mut byte = [0];
            check(
                get(os::read(0, &mut byte)) == 1 && byte[0] == b'N',
                "foreground input",
            );
            return 0;
        }
        "runtime-foreground" => {
            get(runtime::console_owner(0));
            let background = get(os::spawn("probe runtime-console"));
            let nested_background = get(os::spawn("probe runtime-background"));
            let foreground = get(os::spawn("probe runtime-nested"));
            get(runtime::console_owner(foreground));
            check(get(os::wait(foreground)) == 0, "nested lease");
            get(runtime::console_owner(0));
            let descendant = (0..16)
                .filter_map(|i| get(runtime::process_info(i)))
                .find(|p| p.parent == nested_background)
                .unwrap()
                .pid;
            get(runtime::kill(nested_background));
            check(
                get(os::wait(nested_background)) == 137,
                "background parent cancellation",
            );
            get(runtime::kill(descendant));
            get(runtime::kill(background));
            check(get(os::wait(background)) == 137, "background denied input");
            os::println!("runtime: nested console lease OK");
            return 0;
        }
        "runtime-denied" => {
            let pid = args.split_whitespace().nth(2).unwrap().parse().unwrap();
            get(os::control::set_identity(123, 123));
            check(runtime::kill(pid) == Err(os::PERMISSION), "DAC denial");
            return 0;
        }
        _ => {}
    }
    let baseline = get(runtime::memory_info()).free_frames;
    get(os::create("/tmp/runtime-cwd", true));
    let cwd_child = get(os::spawn("probe runtime-cwd-child"));
    let deadline = get(os::monotonic_ms()) + 1000;
    loop {
        match os::control::stat("/tmp/runtime-cwd/ready") {
            Ok(_) => break,
            Err(os::NOT_FOUND) => {
                check(get(os::monotonic_ms()) < deadline, "child cwd ready");
                get(os::thread::sleep_ms(1));
            }
            Err(error) => get::<()>(Err(error)),
        }
    }
    get(os::unlink("/tmp/runtime-cwd/ready"));
    check(
        os::unlink("/tmp/runtime-cwd") == Err(os::BUSY),
        "live child retains its cwd",
    );
    get(runtime::kill(cwd_child));
    check(get(os::wait(cwd_child)) == 137, "cwd child cancellation");
    get(os::unlink("/tmp/runtime-cwd"));
    check(
        get(runtime::memory_info()).free_frames == baseline,
        "cancelled child cwd resources",
    );
    check(
        unsafe { os::raw_syscall(os::RUNTIME_PROCESS_INFO, 0, 0x400000, 0, 0) } == os::INVALID,
        "diagnostic read-only destination",
    );
    check(
        unsafe { os::raw_syscall(os::RUNTIME_MEMORY_INFO, 0, 0, 0, 0) } == os::INVALID,
        "diagnostic invalid destination",
    );
    check(runtime::kill(1) == Err(os::PERMISSION), "init restriction");
    check(
        runtime::kill(0) == Err(os::PERMISSION),
        "zero PID restriction",
    );
    let before = get(runtime::cpu_info(0)).unwrap();
    for mode in [
        "runtime-spin",
        "runtime-console",
        "runtime-pipe",
        "runtime-tcp",
        "runtime-thread",
    ] {
        for _ in 0..3 {
            let mut command = os::buffer::Buffer::<64>::default();
            use core::fmt::Write;
            write!(command, "probe {}", mode).unwrap();
            let pid = get(os::spawn(core::str::from_utf8(command.bytes()).unwrap()));
            check(get(runtime::wait_poll(pid)).is_none(), "live wait");
            check(
                unsafe { os::raw_syscall(os::PROCESS_KILL, pid, 1, 0, 0) } == os::INVALID,
                "reserved kill flags",
            );
            get(os::thread::sleep_ms(60));
            let mut found = None;
            for index in 0..16 {
                if let Some(p) = get(runtime::process_info(index)) {
                    if p.pid == pid {
                        found = Some(p);
                    }
                }
            }
            let info = found.unwrap();
            check(info.owned_frames > 0, "owned physical frames");
            if mode == "runtime-spin" {
                check(info.user_us > 0, "measured ring3 CPU");
            }
            if mode == "runtime-pipe" {
                check(info.io_wait_us > 0, "actual blocking wait");
            }
            if mode == "runtime-tcp" {
                check(info.io_wait_us > 0, "actual pending socket wait");
            }
            let mut denied = os::buffer::Buffer::<64>::default();
            write!(denied, "probe runtime-denied {}", pid).unwrap();
            let other = get(os::spawn(core::str::from_utf8(denied.bytes()).unwrap()));
            check(get(os::wait(other)) == 0, "unauthorized kill");
            get(runtime::kill(pid));
            let deadline = get(os::monotonic_ms()) + 1000;
            loop {
                if let Some(code) = get(runtime::wait_poll(pid)) {
                    check(code == 137, "cancelled status");
                    break;
                }
                check(get(os::monotonic_ms()) < deadline, "bounded cancellation");
                get(os::thread::sleep_ms(1));
            }
            check(
                runtime::kill(pid) == Err(os::NO_PROCESS),
                "retired PID cannot kill reuse",
            );
            check(
                get(runtime::memory_info()).free_frames == baseline,
                "exact resource baseline",
            );
        }
    }
    let latency = get(os::spawn("probe runtime-latency"));
    get(os::thread::sleep_ms(200));
    let info = (0..16)
        .filter_map(|i| get(runtime::process_info(i)))
        .find(|p| p.pid == latency)
        .unwrap();
    check(
        info.io_completed > 0
            && info.io_wait_us >= 40_000
            && info.io_max_us >= 40_000
            && info.io_latency_us >= info.io_max_us,
        "observed I/O latency",
    );
    check(get(os::wait(latency)) == 0, "latency completion");
    check(
        get(runtime::memory_info()).free_frames == baseline,
        "latency resource baseline",
    );
    let after = get(runtime::cpu_info(0)).unwrap();
    check(
        after.user_us > before.user_us && after.kernel_us > before.kernel_us,
        "honest CPU deltas",
    );
    let self_pid = (0..16)
        .filter_map(|i| get(runtime::process_info(i)))
        .find(|p| p.name.starts_with(b"probe"))
        .unwrap()
        .pid;
    check(
        runtime::kill(self_pid) == Err(os::PERMISSION),
        "self restriction",
    );
    os::println!("runtime: kill/reuse/DAC/wait/CPU/frames OK");
    0
}
