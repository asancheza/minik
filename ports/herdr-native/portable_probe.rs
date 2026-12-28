#![no_main]
use crossterm::{
    event::{self, Event, KeyCode},
    terminal,
};
use portable_pty::{CommandBuilder, PtySize, native_pty_system};
use std::io::{Read, Write};
use std::time::{Duration, Instant};

fn receive(reader: &mut impl Read, marker: &str) -> String {
    let mut bytes = Vec::new();
    while !String::from_utf8_lossy(&bytes).contains(marker) {
        let mut buffer = [0; 1024];
        let count = reader.read(&mut buffer).unwrap();
        assert_ne!(count, 0, "unexpected PTY EOF: {bytes:?}");
        bytes.extend_from_slice(&buffer[..count]);
        assert!(bytes.len() < 16384);
    }
    String::from_utf8(bytes).unwrap()
}

fn fd_count() -> u64 {
    let result: i64;
    unsafe {
        std::arch::asm!("int 0x80", inlateout("rax") minik_abi::FD_COUNT => result,
                       in("rdi") 0u64, in("rsi") 0u64, in("rdx") 0u64, in("r10") 0u64,
                       options(nostack));
    }
    assert!(result >= 0);
    result as u64
}

fn parent() {
    let program = std::env::current_exe().unwrap();
    let initial = fd_count();
    for _ in 0..3 {
        let pair = native_pty_system()
            .openpty(PtySize {
                cols: 73,
                rows: 19,
                ..PtySize::default()
            })
            .unwrap();
        let mut command = CommandBuilder::new(&program);
        command.args(["child", "", "a b", "niño"]);
        command.env_clear();
        command.env("EMPTY", "");
        command.env("Case", "UP");
        command.env("case", "down");
        command.cwd("/data");
        let mut child = pair.slave.spawn_command(command).unwrap();
        assert!(child.process_id().unwrap() > 0);
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader().unwrap();
        let mut writer = pair.master.take_writer().unwrap();
        assert!(pair.master.take_writer().is_err());
        receive(&mut reader, "PORTABLE_READY");
        assert_eq!(portable_pty::minik_foreground_group(child.process_id().unwrap()).unwrap(),
                   child.process_id());
        assert!(child.try_wait().unwrap().is_none());
        pair.master
            .resize(PtySize {
                cols: 90,
                rows: 25,
                ..PtySize::default()
            })
            .unwrap();
        assert_eq!(pair.master.get_size().unwrap().cols, 90);
        writer.write_all(b"go\r").unwrap();
        receive(&mut reader, "PORTABLE_DONE");
        let until = Instant::now() + Duration::from_secs(5);
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            assert!(
                Instant::now() < until,
                "native waiter did not publish status"
            );
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(status.exit_code(), 7);
        assert_eq!(child.wait().unwrap().exit_code(), 7);
        drop(writer);
        drop(reader);
        drop(pair.master);
        assert_eq!(portable_pty::minik_foreground_group(child.process_id().unwrap()).unwrap(), None);
        drop(child);
        assert_eq!(fd_count(), initial);
        let pair = native_pty_system().openpty(PtySize::default()).unwrap();
        let mut command = CommandBuilder::new(&program);
        command.arg("ignore-hup");
        command.env_clear();
        let mut child = pair.slave.spawn_command(command).unwrap();
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader().unwrap();
        receive(&mut reader, "PORTABLE_IGNORE_HUP");
        child.kill().unwrap();
        assert_eq!(child.wait().unwrap().signal(), Some("Minik signal 9"));
        drop(reader);
        drop(pair.master);
        drop(child);
        assert_eq!(fd_count(), initial);
    }
    let pair = native_pty_system().openpty(PtySize::default()).unwrap();
    let mut command = CommandBuilder::new(&program);
    command.arg("sleep");
    command.env_clear();
    let mut child = pair.slave.spawn_command(command).unwrap();
    drop(pair.slave);
    let mut reader = pair.master.try_clone_reader().unwrap();
    receive(&mut reader, "PORTABLE_SLEEP");
    child.clone_killer().kill().unwrap();
    assert_eq!(child.wait().unwrap().signal(), Some("Minik signal 1"));
    drop(reader);
    drop(pair.master);
    drop(child);
    assert_eq!(fd_count(), initial);
    let pair = native_pty_system().openpty(PtySize::default()).unwrap();
    let mut command = CommandBuilder::new("cat");
    command.env_clear();
    let mut child = pair.slave.spawn_command(command).unwrap();
    drop(pair.slave);
    let mut reader = pair.master.try_clone_reader().unwrap();
    let mut writer = pair.master.take_writer().unwrap();
    writer.write_all(b"PORTABLE_EOF\n").unwrap();
    drop(writer);
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes).unwrap();
    assert!(String::from_utf8(bytes).unwrap().contains("PORTABLE_EOF"));
    assert!(child.wait().unwrap().success());
    drop(reader);
    drop(pair.master);
    drop(child);
    assert_eq!(fd_count(), initial);
    let pair = native_pty_system().openpty(PtySize::default()).unwrap();
    let mut invalid = CommandBuilder::new("/missing-portable-program");
    invalid.env_clear();
    assert!(pair.slave.spawn_command(invalid).is_err());
    let mut no_control = CommandBuilder::new("sh");
    no_control.set_controlling_tty(false);
    assert!(pair.slave.spawn_command(no_control).is_err());
    drop(pair);
    assert_eq!(fd_count(), initial);
    println!(
        "MINIK_PORTABLE_PTY_PASS actual_child argv_env_cwd live_resize nonblocking_status cached_wait clone_hup kill_escalation writer_eof rollback exact_fds"
    );
}

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    match std::env::args().nth(1).as_deref() {
        Some("child") => {
            assert_eq!(
                std::env::args().skip(2).collect::<Vec<_>>(),
                ["", "a b", "niño"]
            );
            assert_eq!(std::env::vars().count(), 3);
            assert_eq!(std::env::var("EMPTY").unwrap(), "");
            assert_eq!(std::env::var("Case").unwrap(), "UP");
            assert_eq!(std::env::var("case").unwrap(), "down");
            assert_eq!(std::env::current_dir().unwrap().to_str().unwrap(), "/data");
            assert_eq!(terminal::size().unwrap(), (73, 19));
            terminal::enable_raw_mode().unwrap();
            assert!(!event::poll(Duration::ZERO).unwrap());
            println!("PORTABLE_READY");
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut resized = false;
            let mut keys = Vec::new();
            while !resized || keys.len() < 3 {
                let remaining = deadline.checked_duration_since(Instant::now()).unwrap();
                assert!(event::poll(remaining).unwrap(), "missing live resize/input");
                match event::read().unwrap() {
                    Event::Resize(cols, rows) => {
                        assert_eq!((cols, rows), (90, 25));
                        resized = true;
                    }
                    Event::Key(key) => {
                        keys.push(key.code);
                        assert!(keys.len() <= 3);
                    }
                    event => panic!("unexpected terminal event: {event:?}"),
                }
            }
            assert_eq!(
                keys,
                [KeyCode::Char('g'), KeyCode::Char('o'), KeyCode::Enter]
            );
            terminal::disable_raw_mode().unwrap();
            println!("PORTABLE_DONE");
            std::process::exit(7);
        }
        Some(mode @ ("sleep" | "ignore-hup")) => {
            if mode == "ignore-hup" {
                let result: i64;
                unsafe {
                    std::arch::asm!("int 0x80", inlateout("rax") minik_abi::SIGNAL_MASK => result,
                                   in("rdi") 0u64, in("rsi") (1u64 << minik_abi::SIGNAL_HUP),
                                   in("rdx") 0u64, in("r10") 0u64, options(nostack));
                }
                assert_eq!(result, 0);
                println!("PORTABLE_IGNORE_HUP");
            } else {
                println!("PORTABLE_SLEEP");
            }
            loop {
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        _ => parent(),
    }
    std::process::exit(0)
}
