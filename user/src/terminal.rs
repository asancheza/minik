use crate::buffer::Buffer;
use core::fmt::Write;

pub fn print_safe(bytes: &[u8]) {
    if !crate::require(crate::is_console(1), "output descriptor") {
        crate::require(crate::write(bytes), "stream output");
        return;
    }
    let mut output = Buffer::<256>::default();
    for (index, &byte) in bytes.iter().enumerate() {
        if output.bytes().len() + 4 > 256 {
            crate::require(crate::write(output.bytes()), "console output");
            output.clear();
        }
        match byte {
            b'\r' if bytes.get(index + 1) == Some(&b'\n') => {}
            b'\n' | b'\t' | 0x20..=0x7e => output
                .write_char(char::from(byte))
                .expect("bounded console buffer"),
            _ => write!(output, "\\x{:02x}", byte).expect("bounded console buffer"),
        }
    }
    if !output.bytes().is_empty() {
        crate::require(crate::write(output.bytes()), "console output");
    }
}
