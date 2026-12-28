#![no_main]
use ghostty_vt::Terminal;
use std::io::{Read, Write};
#[path = "../../ghostty_allocator.rs"]
mod allocator_contract;
#[path = "../../native.rs"]
mod native;
#[path = "../../pty.rs"]
#[allow(dead_code)] // Other shared PTY methods are exercised by the std probe.
mod pty;

macro_rules! math {
    ($name:ident, $ty:ty) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn $name(value: $ty) -> $ty {
            libm::$name(value)
        }
    };
}
math!(ceil, f64);
math!(exp, f64);
math!(expf, f32);
math!(log, f64);
math!(logf, f32);
math!(round, f64);
math!(trunc, f64);
math!(truncf, f32);

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    if std::env::args().any(|arg| arg == "vtchild") {
        print!(
            "\x1b[31mMINIK_NATIVE_SCREEN\x1b[0m\r\n\x1b]7501;state=working:progress=42:app=native\x1b\\"
        );
        std::io::stdout().flush().unwrap();
        std::process::exit(7);
    }
    allocator_contract::verify_contract();
    for _ in 0..3 {
        let mut screen = Terminal::new(80, 24, 4096);
        let (terminal, mut child) = pty::spawn_pty(
            &["probe".into(), "vtchild".into()],
            &std::collections::BTreeMap::new(),
            "/tmp",
            80,
            24,
        )
        .unwrap();
        let mut reader = terminal.reader().unwrap();
        let mut bytes = [0u8; 256];
        loop {
            let count = reader.read(&mut bytes).unwrap();
            if count == 0 {
                break;
            }
            screen.write(&bytes[..count]);
        }
        assert_eq!(pty::wait(&mut child).unwrap(), (Some(7), None));
        assert!(screen.plain_text().contains("MINIK_NATIVE_SCREEN"));
        let statuses = screen.take_status_reports();
        assert_eq!(statuses.len(), 1);
        assert_eq!(statuses[0].state, "working");
        assert_eq!(statuses[0].progress, Some(42));
        assert_eq!(statuses[0].app, "native");
        screen.resize(90, 25);
        assert_eq!(screen.size(), (90, 25));
        if std::env::args().any(|arg| arg == "abort") {
            panic!("MINIK_GHOSTTY_ABORT_EXPECTED");
        }
    }
    println!(
        "MINIK_GHOSTTY_NATIVE original_screen live_pty ansi osc7501 resize allocator_threads=2 cleanup"
    );
    std::process::exit(0)
}
