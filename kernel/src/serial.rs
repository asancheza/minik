use crate::io::{inb, outb};
use core::fmt::{self, Write};

pub fn init() {
    unsafe {
        outb(0x3f9, 0);
        outb(0x3fb, 0x80);
        outb(0x3f8, 1);
        outb(0x3f9, 0);
        outb(0x3fb, 3);
        outb(0x3fa, 0xc7);
        outb(0x3fc, 0x0b);
    }
}

pub fn write(bytes: &[u8]) {
    crate::native_console::write(bytes);
    for &byte in bytes {
        if byte == b'\n' {
            put(b'\r');
        }
        put(byte);
    }
}

fn put(byte: u8) {
    unsafe {
        while inb(0x3fd) & 0x20 == 0 {
            core::hint::spin_loop();
        }
        outb(0x3f8, byte);
    }
}

pub fn read() -> Option<u8> {
    unsafe { (inb(0x3fd) & 1 != 0).then(|| inb(0x3f8)) }
}

pub fn print(args: fmt::Arguments<'_>) {
    struct Console;
    impl Write for Console {
        fn write_str(&mut self, text: &str) -> fmt::Result {
            write(text.as_bytes());
            Ok(())
        }
    }
    Console.write_fmt(args).expect("serial formatting");
}

#[macro_export]
macro_rules! log {
    ($($arg:tt)*) => { $crate::serial::print(core::format_args!($($arg)*)) };
}
