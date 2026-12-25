#![no_std]
#![no_main]
use minik_user::{self as os, display::Display};
minik_user::entry!(main);

fn call(n: u64, a: u64) -> i64 {
    unsafe { os::raw_syscall(n, a, 0, 0, 0) }
}

fn main() -> i32 {
    let mut args = [0; os::MAX_ARGS];
    let args = os::require(os::args(&mut args), "display-probe args");
    let mode = args.split_whitespace().nth(1).unwrap_or("bounds");
    if mode == "denied" {
        assert!(matches!(Display::acquire(), Err(os::PERMISSION)));
        let span = os::DisplaySpan::default();
        let mut event = os::DisplayInput::default();
        assert_eq!(
            call(os::DISPLAY_SPAN, &span as *const _ as u64),
            os::PERMISSION
        );
        assert_eq!(
            call(os::DISPLAY_INPUT, &mut event as *mut _ as u64),
            os::PERMISSION
        );
        assert_eq!(call(os::DISPLAY_RELEASE, 0), os::PERMISSION);
        os::println!("display-probe: denied");
        return 0;
    }
    if mode == "busy" {
        assert!(matches!(Display::acquire(), Err(os::BUSY)));
        os::println!("display-probe: busy");
        return 0;
    }
    assert_eq!(call(os::DISPLAY_ACQUIRE, 0), os::INVALID);
    let display = os::require(Display::acquire(), "display-probe acquire");
    if mode == "fault" {
        os::println!("display-probe: intentional user UD2 with live lease");
        unsafe {
            core::arch::asm!("ud2", options(noreturn));
        }
    }
    if mode == "exit" {
        os::exit(23);
    }
    if mode == "dropid" {
        os::require(
            os::control::set_identity(1001, 1001),
            "drop display identity",
        );
        core::mem::forget(display);
        assert!(matches!(Display::acquire(), Err(os::PERMISSION)));
        os::println!("display-probe: identity retired");
        return 0;
    }
    if mode == "jail" {
        os::require(os::jail_enter("/data", 1001, 1001), "jail display owner");
        core::mem::forget(display);
        assert!(matches!(Display::acquire(), Err(os::PERMISSION)));
        os::println!("display-probe: jail retired");
        return 0;
    }
    if mode == "hold" {
        os::println!("display-probe: holding pid={}", call(os::SELF_PID, 0));
        loop {
            os::require(os::thread::sleep_ms(10), "hold sleep");
        }
    }
    assert!(matches!(Display::acquire(), Err(os::BUSY)));
    assert_eq!(call(os::DISPLAY_INPUT, 0), os::INVALID);
    assert_eq!(call(os::DISPLAY_ACQUIRE, 0x400000), os::INVALID);
    let pixel = 0u32;
    let mut span = os::DisplaySpan {
        x: 0,
        y: 0,
        count: 1,
        pixels: &pixel as *const _ as u64,
    };
    let send = |span: &os::DisplaySpan| call(os::DISPLAY_SPAN, span as *const _ as u64);
    assert_eq!(send(&span), 0);
    span.x = display.info.width;
    assert_eq!(send(&span), os::INVALID);
    span.x = u64::MAX;
    assert_eq!(send(&span), os::INVALID);
    span.x = 0;
    span.y = display.info.height;
    assert_eq!(send(&span), os::INVALID);
    span.y = 0;
    span.count = 1025;
    assert_eq!(send(&span), os::INVALID);
    span.count = 0;
    assert_eq!(send(&span), os::INVALID);
    span.count = 1;
    span.pixels = 0;
    assert_eq!(send(&span), os::INVALID);
    span.pixels = 0xffff_8000_0000_0000;
    assert_eq!(send(&span), os::INVALID);
    assert_eq!(
        unsafe { os::raw_syscall(os::DISPLAY_SPAN, &span as *const _ as u64, 1, 0, 0) },
        os::INVALID
    );
    drop(display);
    assert_eq!(call(os::DISPLAY_RELEASE, 0), os::PERMISSION);
    assert_eq!(call(os::DISPLAY_INPUT, 0), os::INVALID);
    os::println!("display-probe: bounds/copies/ownership/release OK");
    0
}
