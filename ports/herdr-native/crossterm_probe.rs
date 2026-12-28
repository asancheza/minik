#![no_main]

#[path = "native.rs"]
#[allow(dead_code)]
mod native;
#[path = "pty.rs"]
#[allow(dead_code)]
mod pty;

use crossterm::event::{self, Event, KeyCode, KeyModifiers};
use crossterm::terminal;
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::time::Duration;

fn receive(reader: &mut impl Read, marker: &str) -> String {
    let mut output = Vec::new();
    while !String::from_utf8_lossy(&output).contains(marker) {
        let mut buffer = [0; 1024];
        let count = reader.read(&mut buffer).unwrap();
        assert_ne!(count, 0, "PTY closed before {marker}: {output:?}");
        output.extend_from_slice(&buffer[..count]);
        assert!(output.len() < 16384, "unbounded PTY output");
    }
    String::from_utf8(output).unwrap()
}

fn child() {
    assert_eq!(terminal::size().unwrap(), (73, 19));
    let dimensions = terminal::window_size().unwrap();
    assert_eq!((dimensions.width, dimensions.height), (0, 0));
    assert!(!terminal::is_raw_mode_enabled().unwrap());
    terminal::enable_raw_mode().unwrap();
    terminal::enable_raw_mode().unwrap();
    assert!(!event::poll(Duration::ZERO).unwrap());
    println!("RAW_READY");
    let expected = [
        (KeyCode::Up, KeyModifiers::NONE),
        (KeyCode::Char('β'), KeyModifiers::NONE),
        (KeyCode::Char('b'), KeyModifiers::CONTROL),
        (KeyCode::Esc, KeyModifiers::NONE),
    ];
    for (code, modifiers) in expected {
        assert!(event::poll(Duration::from_secs(5)).unwrap());
        let Event::Key(key) = event::read().unwrap() else {
            panic!("expected keyboard input")
        };
        assert_eq!((key.code, key.modifiers), (code, modifiers));
    }
    println!("KEYS_READY");
    assert!(event::poll(Duration::from_secs(5)).unwrap());
    assert_eq!(event::read().unwrap(), Event::Resize(74, 20));
    assert_eq!(terminal::size().unwrap(), (74, 20));
    assert_eq!(crossterm::cursor::position().unwrap(), (8, 3));
    assert!(terminal::supports_keyboard_enhancement().unwrap());
    assert!(!event::poll(Duration::from_millis(30)).unwrap());
    terminal::disable_raw_mode().unwrap();
    terminal::disable_raw_mode().unwrap();
    assert!(!terminal::is_raw_mode_enabled().unwrap());
    println!("CROSSTERM_CHILD_PASS");
}

fn parent() {
    let program = std::env::current_exe()
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();
    let result = std::process::Command::new(&program)
        .arg("notty")
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(result.status.success());
    assert!(
        String::from_utf8(result.stdout)
            .unwrap()
            .contains("NOT_TTY_PASS")
    );
    for _ in 0..3 {
        let (terminal, mut process) = pty::spawn_pty(
            &[program.clone(), "child".into()],
            &BTreeMap::new(),
            "/",
            73,
            19,
        )
        .unwrap();
        let mut reader = terminal.reader().unwrap();
        let mut writer = terminal.writer().unwrap();
        receive(&mut reader, "RAW_READY");
        assert!(terminal.termios().unwrap() == minik_abi::Termios::RAW);
        writer.write_all(b"\x1b[").unwrap();
        std::thread::sleep(Duration::from_millis(5));
        writer.write_all(b"A\xce").unwrap();
        std::thread::sleep(Duration::from_millis(5));
        writer.write_all(b"\xb2\x02\x1b").unwrap();
        receive(&mut reader, "KEYS_READY");
        terminal.resize(74, 20).unwrap();
        receive(&mut reader, "\x1b[6n");
        writer.write_all(b"\x1b[4;9R").unwrap();
        receive(&mut reader, "\x1b[?u\x1b[c");
        writer.write_all(b"\x1b[?0u\x1b[?1;2c").unwrap();
        receive(&mut reader, "CROSSTERM_CHILD_PASS");
        assert_eq!(pty::wait(&mut process).unwrap(), (Some(0), None));
        assert!(terminal.termios().unwrap() == minik_abi::Termios::COOKED);
    }
    println!(
        "MINIK_CROSSTERM_PASS real_pty raw_restore split_utf8_arrow ctrl_escape resize cursor keyboard timeout"
    );
}

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    if std::env::args().nth(1).as_deref() == Some("child") {
        child();
    } else if std::env::args().nth(1).as_deref() == Some("notty") {
        assert!(terminal::enable_raw_mode().is_err());
        assert!(!terminal::is_raw_mode_enabled().unwrap());
        assert!(terminal::size().is_err());
        println!("NOT_TTY_PASS");
    } else {
        parent();
    }
    std::process::exit(0)
}
