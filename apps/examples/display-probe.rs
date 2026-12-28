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
    if mode == "pages" {
        let region = os::require(
            os::memory::reserve(2, os::VM_READ | os::VM_WRITE),
            "reserve pixel pages",
        );
        let spacer = os::require(
            os::memory::reserve(1, os::VM_READ | os::VM_WRITE),
            "reserve spacer page",
        );
        let zero = os::require(
            os::memory::reserve(1, os::VM_READ | os::VM_WRITE),
            "reserve zero page",
        );
        assert_eq!(spacer, region + 8192);
        let source = region + 4092;
        unsafe {
            let pixels = source as *mut u32;
            pixels.write(0x00ff_0000);
            (spacer as *mut u32).write(0xdead_beef);
            pixels.add(1).write(0xff00_ff00);
            pixels.add(2).write(0x8000_00ff);
            ((region + 8192 - 4) as *mut u32).write(0xff11_2233);
        }
        os::require(
            os::memory::protect(region, 2, os::VM_READ),
            "readonly pixels",
        );
        let mut span = os::DisplaySpan {
            x: 0,
            y: 0,
            count: 3,
            pixels: source,
        };
        let send = |span: &os::DisplaySpan| call(os::DISPLAY_SPAN, span as *const _ as u64);
        assert_eq!(send(&span), 0);
        os::require(
            display.span(4, 0, &[0xff12_3456, 0xffab_cdef]),
            "sentinel pixels",
        );
        os::require(os::memory::unmap(spacer, 1), "unmap next pixel page");
        span.x = 4;
        span.count = 2;
        span.pixels = region + 8192 - 4;
        assert_eq!(send(&span), os::INVALID);
        span.x = 8;
        span.pixels = zero;
        assert_eq!(send(&span), 0);
        span.pixels = 0x8000_0000 - 4;
        assert_eq!(send(&span), os::INVALID);
        os::require(os::memory::unmap(region, 2), "unmap readonly pixel pages");
        os::require(os::memory::unmap(zero, 1), "unmap zero pixel page");
        os::println!("display-probe: cross-page/readonly/zero/invalid checked; pixels ready");
        os::require(os::thread::sleep_ms(2000), "pixel proof wait");
        drop(display);
        os::println!("display-probe: page-copy lease released");
        return 0;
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
