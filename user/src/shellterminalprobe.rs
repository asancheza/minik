use minik_user as os;

fn check(value: bool, name: &str) {
    if !value {
        os::println!("shellterm: FAILED {}", name);
        os::exit(1);
    }
}

pub fn run(raw: &str) -> i32 {
    match raw.split_ascii_whitespace().nth(1) {
        Some("shellterm-args") => {
            for (index, arg) in os::require(os::argv(), "shellterm: argv")
                .iter()
                .enumerate()
            {
                os::println!("arg {} {} [{}]", index, arg.len(), arg);
            }
            for entry in os::require(os::environment(), "shellterm: env").iter() {
                os::println!("env [{}]", entry);
            }
            os::println!("raw [{}]", raw);
        }
        Some("shellterm-inherit") => {
            let argv = os::require(os::argv(), "argv");
            if argv.count == 4 {
                check(
                    argv.iter().nth(2) == Some("") && argv.iter().nth(3) == Some("quoted name"),
                    "structured child arguments",
                );
            }
            check(
                os::require(os::environment(), "env").get("TEST") == Some("parent value"),
                "inherit",
            );
            os::require(os::env_set("TEST", "child"), "child env");
            check(
                os::terminal::poll_cancel() == Err(os::PERMISSION),
                "controller authority",
            );
            return 29;
        }
        Some("shellterm-open") => {
            let argv = os::require(os::argv(), "argv");
            let path = argv.iter().nth(2).unwrap_or("");
            let fd = os::require(os::open(path, os::OPEN_READ), "quoted filename");
            let mut bytes = [0; 32];
            let count = os::require(os::read(fd, &mut bytes), "quoted filename read");
            os::require(os::close(fd), "quoted filename close");
            os::println!(
                "shellterm: opened [{}]",
                core::str::from_utf8(&bytes[..count]).unwrap()
            );
        }
        Some("shellterm-jail") => {
            check(os::require(os::jail_info(), "jail").handle != 0, "jailed");
            check(
                os::require(os::environment(), "jail env").get("TEST") == Some("hello world"),
                "jail environment",
            );
            let mut argv = os::ArgVector::EMPTY;
            argv.push("echo", os::MAX_ARGC).unwrap();
            argv.push("inside jail", os::MAX_ARGC).unwrap();
            let child = os::require(
                os::spawn_vector("/echo", "echo inside jail", &argv, None),
                "jailed vector spawn",
            );
            check(os::require(os::wait(child), "jail wait") == 0, "jail child");
            check(
                os::spawn_vector("/bin/echo", "echo forbidden", &argv, None) == Err(os::NOT_FOUND),
                "jail root lookup",
            );
            check(
                os::terminal::poll_cancel() == Err(os::PERMISSION),
                "jail controller denial",
            );
            os::println!("shellterm: jailed vector/environment/root contract OK");
        }
        Some("shellterm-jail-controller") => {
            os::require(os::runtime::console_owner(0), "own controller");
            os::require(os::terminal::mode(os::TERMINAL_COOKED), "own cooked mode");
            os::println!("shellterm: jail-mode-ready");
            os::require(os::thread::sleep_ms(500), "jail input delay");
            check(
                !os::require(os::terminal::poll_cancel(), "buffer cooked bytes"),
                "no cancellation",
            );
            os::require(os::jail_enter("/bin", 1001, 77), "controller jail entry");
            check(
                os::require(os::terminal::info(), "fresh jail mode").mode == os::TERMINAL_RAW,
                "controller cleared to raw",
            );
            check(
                os::terminal::read_timeout(0, &mut [0; 1], 0) == Err(os::WOULD_BLOCK),
                "old controller input cleared",
            );
            check(
                os::terminal::poll_cancel() == Err(os::PERMISSION),
                "jail cannot retain controller",
            );
            os::println!("shellterm: jail entry clears old controller mode/input OK");
        }
        Some("shellterm-read") => {
            os::println!("shellterm: input-ready");
            let mut bytes = [0; 300];
            let count = os::require(os::read(0, &mut bytes), "shellterm: read");
            os::println!(
                "shellterm: read {} [{}]",
                count,
                core::str::from_utf8(&bytes[..count]).unwrap_or("non-UTF8")
            );
        }
        Some("shellterm-raw") => {
            os::println!("shellterm: raw-ready");
            let byte = os::require(os::read_key(), "shellterm: key");
            os::println!("shellterm: key {}", byte);
        }
        Some("shellterm-timed") | Some("shellterm-timedwait") => {
            let saved = os::require(os::terminal::info(), "terminal info");
            os::println!("shellterm: timed-ready mode={}", saved.mode);
            let mut bytes = [0; 32];
            let count = os::require(
                os::terminal::read_timeout(0, &mut bytes, 60_000),
                "timed console read",
            );
            os::println!(
                "shellterm: timed {} [{}]",
                count,
                core::str::from_utf8(&bytes[..count]).unwrap()
            );
        }
        Some("shellterm-producer") => {
            os::require(os::thread::sleep_ms(1000), "producer delay");
            os::eprintln!("shellterm: producer-done");
        }
        Some("shellterm-loop") => loop {
            core::hint::spin_loop();
        },
        Some("shellterm-boundary") | Some("shellterm-boundary-eof") => {
            os::println!("shellterm: boundary-ready");
            os::require(os::thread::sleep_ms(500), "boundary delay");
            if raw.ends_with("-eof") {
                check(
                    os::terminal::mode(os::TERMINAL_RAW) == Err(os::BUSY),
                    "pending EOF mode error",
                );
                check(
                    os::require(os::read(0, &mut [0; 1]), "EOF read") == 0,
                    "pending EOF retained",
                );
                os::require(os::terminal::mode(os::TERMINAL_RAW), "raw after EOF");
                os::println!("shellterm: pending EOF retained OK");
            } else {
                os::require(os::terminal::mode(os::TERMINAL_RAW), "boundary raw");
                check(
                    os::require(os::read_key(), "first raw key") == b'a',
                    "first buffered key",
                );
                check(
                    os::require(os::read_key(), "second raw key") == b'b',
                    "second buffered key",
                );
                os::println!("shellterm: buffered cooked bytes retained in raw OK");
            }
        }
        Some("shellterm-native") => {
            let baseline = os::require(os::memory_info(), "memory").free_pages;
            let saved = os::require(os::terminal::info(), "terminal mode info");
            check(saved.mode <= os::TERMINAL_COOKED, "actual terminal mode");
            let start = os::require(os::monotonic_ms(), "timeout clock");
            check(
                os::terminal::read_timeout(0, &mut [0; 1], 50) == Err(os::WOULD_BLOCK),
                "timed no-data",
            );
            check(
                os::require(os::monotonic_ms(), "timeout clock") - start >= 50,
                "real timeout",
            );
            os::require(os::terminal::mode(saved.mode), "restore actual mode");
            let previous = os::require(os::environment(), "env");
            os::require(os::env_set("TEST", "parent value"), "env set");
            for _ in 0..8 {
                let child = os::require(os::spawn("probe shellterm-inherit"), "legacy spawn");
                check(
                    os::require(os::wait(child), "wait") == 29,
                    "legacy child status",
                );
                let mut argv = os::ArgVector::EMPTY;
                argv.push("probe", os::MAX_ARGC).unwrap();
                argv.push("shellterm-inherit", os::MAX_ARGC).unwrap();
                argv.push("", os::MAX_ARGC).unwrap();
                argv.push("quoted name", os::MAX_ARGC).unwrap();
                let child = os::require(
                    os::spawn_vector("/bin/probe", "probe shellterm-inherit", &argv, None),
                    "vector spawn",
                );
                check(
                    os::require(os::wait(child), "wait") == 29,
                    "vector child status",
                );
                check(
                    os::require(os::environment(), "env").get("TEST") == Some("parent value"),
                    "parent isolated",
                );
                check(
                    os::require(os::memory_info(), "memory").free_pages == baseline,
                    "exact cleanup",
                );
            }
            for (call, a, b, c, d, expected) in [
                (os::GET_ARGV, u64::MAX, 0, 0, 0, os::INVALID),
                (os::GET_ENV, 0x400000, 0, 0, 0, os::INVALID),
                (os::SPAWN_VECTOR, u64::MAX, 0, 0, 0, os::INVALID),
                (os::SPAWN_VECTOR, 0, 1, 0, 0, os::INVALID),
                (os::TERMINAL_MODE, 2, 0, 0, 0, os::INVALID),
                (os::TERMINAL_POLL, 0, 1, 0, 0, os::INVALID),
                (os::TERMINAL_INFO, u64::MAX, 0, 0, 0, os::INVALID),
                (os::TERMINAL_INFO, 0, 1, 0, 0, os::INVALID),
                (os::TERMINAL_READ, 0, 0, 4097, 0, os::TOO_LARGE),
                (os::TERMINAL_READ, 0, 0, 1, 60_001, os::INVALID),
            ] {
                check(
                    unsafe { os::raw_syscall(call, a, b, c, d) } == expected,
                    "checked syscall",
                );
            }
            check(os::env_set("1BAD", "x") == Err(os::INVALID), "env name");
            check(
                os::env_set("TEST", core::str::from_utf8(&[b'x'; 129]).unwrap())
                    == Err(os::TOO_LARGE),
                "env bounds",
            );
            let file = os::require(os::open("/etc/motd", os::OPEN_READ), "non-console");
            check(
                os::terminal::read_timeout(file, &mut [0; 1], 0) == Err(os::BAD_FD),
                "non-console timed read",
            );
            os::require(os::close(file), "non-console close");
            let mut invalid = os::ArgVector::EMPTY;
            invalid.count = 1;
            invalid.used = 512;
            invalid.bytes.fill(b'x');
            let request = os::SpawnVector {
                program: b"/bin/probe".as_ptr() as u64,
                program_len: 10,
                command: b"probe child".as_ptr() as u64,
                command_len: 11,
                argv: &invalid as *const _ as u64,
                stdio: 0,
            };
            check(
                unsafe { os::raw_syscall(os::SPAWN_VECTOR, &request as *const _ as u64, 0, 0, 0) }
                    == os::INVALID,
                "malformed vector",
            );
            invalid.used = u64::MAX;
            check(
                unsafe { os::raw_syscall(os::SPAWN_VECTOR, &request as *const _ as u64, 0, 0, 0) }
                    == os::TOO_LARGE,
                "vector count bounds",
            );
            check(
                os::require(os::memory_info(), "memory").free_pages == baseline,
                "rejected vector cleanup",
            );
            os::require(os::env_unset("TEST"), "env unset");
            if let Some(value) = previous.get("TEST") {
                os::require(os::env_set("TEST", value), "env restore");
            }
            os::println!("shellterm: native argv/env inheritance, isolation, pointer bounds, exact cleanup OK");
        }
        _ => return 2,
    }
    0
}
