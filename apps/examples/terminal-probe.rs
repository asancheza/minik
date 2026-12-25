#![no_std]
#![no_main]
use minik_user::{self as os, buffer::Buffer, graphical_console::Console};
os::entry!(main);

fn until(console: &Console, needle: &str) {
    let mut captured = Buffer::<16384>::default();
    let deadline = os::require(os::monotonic_ms(), "clock") + 30000;
    loop {
        let mut bytes = [0; 1024];
        let count = os::require(console.output(&mut bytes), "probe output");
        use core::fmt::Write;
        captured
            .write_str(core::str::from_utf8(&bytes[..count]).expect("ASCII shell"))
            .expect("bounded output");
        if captured.text().contains(needle) {
            return;
        }
        assert!(
            os::require(os::monotonic_ms(), "clock") < deadline,
            "terminal output timeout"
        );
        os::require(os::thread::sleep_ms(2), "probe sleep");
    }
}
fn send(console: &Console, bytes: &[u8]) {
    assert_eq!(
        os::require(console.input(bytes), "probe input"),
        bytes.len()
    );
}
fn main() -> i32 {
    let mut args = [0; os::MAX_ARGS];
    let mode = os::require(os::args(&mut args), "probe args")
        .split_whitespace()
        .nth(1)
        .unwrap_or("");
    if mode == "steal" {
        let mut bytes = [0u8; 1];
        for call in [os::GRAPHICAL_CONSOLE_INPUT, os::GRAPHICAL_CONSOLE_OUTPUT] {
            assert_eq!(
                unsafe { os::raw_syscall(call, bytes.as_mut_ptr() as u64, 1, 0, 0) },
                os::PERMISSION
            );
        }
        assert_eq!(
            unsafe { os::raw_syscall(os::GRAPHICAL_CONSOLE_CLOSE, 0, 0, 0, 0) },
            os::PERMISSION
        );
        os::println!("terminal-probe: master isolated");
        return 0;
    }
    if mode == "denied" {
        assert!(matches!(Console::open(), Err(os::PERMISSION)));
        os::println!("terminal-probe: denied");
        return 0;
    }
    let console = os::require(Console::open(), "probe open");
    until(&console, "minik> ");
    if mode == "fault" {
        unsafe {
            core::arch::asm!("ud2", options(noreturn));
        }
    }
    if mode == "exit" {
        core::mem::forget(console);
        os::exit(23);
    }
    if mode == "dropid" {
        os::require(
            os::control::set_identity(1001, 1001),
            "retire owner identity",
        );
        os::require(console.close(), "close retired owner");
        os::println!("terminal-probe: identity retired");
        return 0;
    }
    if mode == "hold" {
        os::println!("terminal-probe: holding pid={}", unsafe {
            os::raw_syscall(os::SELF_PID, 0, 0, 0, 0)
        });
        loop {
            os::require(os::thread::sleep_ms(10), "hold");
        }
    }
    assert!(matches!(Console::open(), Err(os::BUSY)));
    assert_eq!(
        unsafe { os::raw_syscall(os::GRAPHICAL_CONSOLE_OUTPUT, 0, 1, 0, 0) },
        os::INVALID
    );
    assert_eq!(
        unsafe { os::raw_syscall(os::GRAPHICAL_CONSOLE_INPUT, 0, 4097, 0, 0) },
        os::INVALID
    );
    send(&console, b"pwd\r");
    until(&console, "\n/\nminik> ");
    send(&console, b"echo native-child\r");
    until(&console, "\nnative-child\nminik> ");
    send(&console, b"/data/terminal-probe steal\r");
    until(&console, "master isolated\nminik> ");
    send(&console, b"terminal cooked\r");
    until(&console, "minik> ");
    send(&console, b"cat -\r");
    os::require(os::thread::sleep_ms(50), "cat start");
    send(&console, b"interactive\n\x04");
    until(&console, "\ninteractive\nminik> ");
    send(&console, b"cat -\r");
    os::require(os::thread::sleep_ms(50), "cancel start");
    send(&console, b"\x03");
    until(&console, "minik> ");
    send(&console, b"terminal raw\r");
    until(&console, "minik> ");
    send(
        &console,
        b"python -c for i in range(800): print('background') &\r",
    );
    until(&console, "minik> ");
    os::require(os::thread::sleep_ms(150), "backpressure background writer");
    until(&console, "done 0 ");
    send(&console, b"sh\r");
    until(&console, "RAM files disappear on reboot.\nminik> ");
    send(&console, b"python -c while True: print('flood')\r");
    until(&console, "\nflood\n");
    os::require(os::thread::sleep_ms(200), "fill output queue");
    os::require(console.close(), "probe close");
    let console = os::require(Console::open(), "reopen");
    until(&console, "minik> ");
    send(&console, b"exit\r");
    while os::require(os::runtime::wait_poll(console.pid), "wait shell").is_none() {
        let mut bytes = [0; 1024];
        os::require(console.output(&mut bytes), "drain");
        os::require(os::thread::sleep_ms(2), "wait");
    }
    os::require(console.close(), "close exited shell");
    os::println!("terminal-probe: native shell/child/input/cancel/exit/reopen OK");
    0
}
