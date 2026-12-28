use crate::pty;
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn native(number: u64, a: u64, b: u64, c: u64) -> usize {
    let result: i64;
    unsafe {
        core::arch::asm!(
            "int 0x80",
            inlateout("rax") number => result,
            in("rdi") a, in("rsi") b,
            in("rdx") c, in("r10") 0u64,
            options(nostack),
        );
    }
    assert!(result >= 0);
    result as usize
}

pub fn idle() -> ! {
    let raw = minik_abi::Termios::RAW;
    native(minik_abi::TTY_SET, 0, (&raw const raw) as u64, 0);
    println!("PTY_IDLE_READY");
    std::thread::sleep(Duration::from_secs(30));
    std::process::exit(0)
}

pub fn exit_child() -> ! {
    assert_eq!(
        std::env::args().collect::<Vec<_>>(),
        ["probe", "pty-exit", "", "a b", "\u{e9}"]
    );
    assert_eq!(std::env::vars().collect::<BTreeMap<_, _>>(), environment());
    println!("PTY_EXIT_TYPED_OK");
    std::process::exit(7)
}

fn environment() -> BTreeMap<String, String> {
    [
        ("HOME", "/tmp"),
        ("PATH", "/bin"),
        ("SHELL", "/bin/sh"),
        ("USER", "root"),
        ("LANG", "C.UTF-8"),
        ("TERM", "xterm-256color"),
        ("COLORTERM", "truecolor"),
        ("TERM_PROGRAM", "ghostty"),
        ("TERM_PROGRAM_VERSION", "1.3.2-dev"),
        ("HC_SESSION", "native"),
        ("HC_TERMINAL_ID", "t1"),
        ("HC_TERMINAL_SOCKET", "/tmp/hc-native.sock"),
        ("HC_SCOPE", "native-scope"),
        ("PWD", "/tmp"),
        ("OSC7577_TOKEN", "native-resume"),
        ("STD_CHECK", "native-pty-env"),
    ]
    .into_iter()
    .map(|(key, value)| (key.into(), value.into()))
    .collect()
}

fn shell_ready(terminal: &pty::Pty, reader: &mut pty::PtyIo) {
    let mut output = Vec::new();
    while !output.ends_with(b"minik> ") {
        let mut bytes = [0; 256];
        let count = reader.read(&mut bytes).unwrap();
        assert!(
            count != 0 && output.len() + count < 4096,
            "shell prompt missing"
        );
        output.extend_from_slice(&bytes[..count]);
    }
    assert!(
        terminal.termios().unwrap()
            == minik_abi::Termios {
                flags: minik_abi::TTY_OPOST | minik_abi::TTY_ONLCR,
                ..minik_abi::Termios::RAW
            }
    );
}

pub fn run() {
    let descriptors = native(minik_abi::FD_COUNT, 0, 0, 0);
    let env = environment();
    let mut too_many = env.clone();
    too_many.insert("EXTRA".into(), "not-truncated".into());
    assert_eq!(
        pty::spawn_pty(&["sh".into()], &too_many, "/tmp", 80, 24)
            .err()
            .unwrap()
            .raw_os_error(),
        Some(minik_abi::TOO_LARGE as i32),
    );
    assert_eq!(native(minik_abi::FD_COUNT, 0, 0, 0), descriptors);
    for _ in 0..20 {
        assert!(pty::spawn_pty(&["no-herdr-binary".into()], &env, "/tmp", 80, 24).is_err());
        assert_eq!(native(minik_abi::FD_COUNT, 0, 0, 0), descriptors);
        assert!(pty::spawn_pty(&["sh".into()], &env, "/tmp", 80, 0).is_err());
        assert_eq!(native(minik_abi::FD_COUNT, 0, 0, 0), descriptors);
    }
    for _ in 0..3 {
        let (terminal, mut child) = pty::spawn_pty(&["sh".into()], &env, "/tmp", 80, 24).unwrap();
        let session = child.session().unwrap();
        assert_eq!(session.pid, u64::from(child.id()));
        assert_eq!(session.group, session.pid);
        assert_eq!(session.session, session.pid);
        assert_eq!(terminal.foreground().unwrap(), child.id() as i32);
        terminal.resize(90, 25).unwrap();
        assert_eq!(
            terminal.signal(child.id(), 18).unwrap_err().kind(),
            std::io::ErrorKind::Unsupported
        );
        let mut reader = terminal.reader().unwrap();
        shell_ready(&terminal, &mut reader);
        terminal
            .writer()
            .unwrap()
            .write_all(b"echo HERDR_NATIVE_LIVE\npwd\rexit\n")
            .unwrap();
        let mut output = Vec::new();
        reader.read_to_end(&mut output).unwrap();
        let output = String::from_utf8(output).unwrap();
        assert!(output
            .lines()
            .any(|line| line.trim_end_matches('\r') == "HERDR_NATIVE_LIVE"));
        assert!(output
            .lines()
            .any(|line| line.trim_end_matches('\r') == "/tmp"));
        assert_eq!(pty::wait(&mut child).unwrap(), (Some(0), None));
        assert_eq!(pty::wait(&mut child).unwrap(), (Some(0), None));
        let (terminal, mut child) = pty::spawn_pty(
            &[
                "probe".into(),
                "pty-exit".into(),
                "".into(),
                "a b".into(),
                "\u{e9}".into(),
            ],
            &env,
            "/tmp",
            80,
            24,
        )
        .unwrap();
        let mut output = String::new();
        terminal
            .reader()
            .unwrap()
            .read_to_string(&mut output)
            .unwrap();
        assert!(output.contains("PTY_EXIT_TYPED_OK"));
        assert_eq!(pty::wait(&mut child).unwrap(), (Some(7), None));
    }
    for _ in 0..3 {
        let (terminal, mut child) =
            pty::spawn_pty(&["probe".into(), "pty-idle".into()], &env, "/tmp", 80, 24).unwrap();
        let mut reader = terminal.reader().unwrap();
        let mut writer = terminal.writer().unwrap();
        let mut ready = [0; 15];
        reader.read_exact(&mut ready).unwrap();
        assert_eq!(&ready, b"PTY_IDLE_READY\n");
        terminal.set_termios(minik_abi::Termios::RAW).unwrap();
        let started = Arc::new(AtomicUsize::new(0));
        let read_started = started.clone();
        let reading = std::thread::spawn(move || {
            read_started.fetch_add(1, Ordering::SeqCst);
            assert_eq!(reader.read(&mut [0; 32]).unwrap(), 0);
        });
        let write_started = started.clone();
        let writing = std::thread::spawn(move || {
            write_started.fetch_add(1, Ordering::SeqCst);
            let error = writer.write_all(&vec![b'a'; 256 * 1024]).unwrap_err();
            assert_eq!(error.kind(), std::io::ErrorKind::BrokenPipe);
        });
        let deadline = Instant::now() + Duration::from_secs(2);
        while started.load(Ordering::SeqCst) != 2 {
            assert!(Instant::now() < deadline, "native PTY loops did not start");
            std::thread::yield_now();
        }
        std::thread::sleep(Duration::from_millis(10));
        assert!(!reading.is_finished() && !writing.is_finished());
        let pid = child.id();
        drop(terminal);
        reading.join().unwrap();
        writing.join().unwrap();
        let mut replacement = pty::spawn_pty(&["sh".into()], &env, "/tmp", 80, 24).unwrap();
        let mut replacement_reader = replacement.0.reader().unwrap();
        shell_ready(&replacement.0, &mut replacement_reader);
        replacement
            .0
            .writer()
            .unwrap()
            .write_all(b"exit\n")
            .unwrap();
        let mut bytes = Vec::new();
        replacement_reader.read_to_end(&mut bytes).unwrap();
        assert_eq!(pty::wait(&mut replacement.1).unwrap(), (Some(0), None));
        // Releasing the final master sends real SIGHUP to the idle child.
        assert_eq!(pty::wait(&mut child).unwrap(), (None, Some(1)));
        assert_ne!(pid, replacement.1.id());
    }
    assert_eq!(native(minik_abi::FD_COUNT, 0, 0, 0), descriptors);
    println!(
        "MINIK_HERDR_PTY live=3 cancel_read_write=3 failed_spawn=40 env=16 shell_raw_self session cwd status resize"
    );
}
