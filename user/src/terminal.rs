use crate::buffer::Buffer;
use core::fmt::Write;

pub struct Screen;

impl Screen {
    pub fn enter() -> Self {
        crate::print!("\x1b[?1049h\x1b[?25l\x1b[2J\x1b[H");
        Self
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        crate::print!("\x1b[0m\x1b[?25h\x1b[?1049l");
    }
}

#[derive(Default)]
pub struct Keys {
    escape: u8,
}

impl Keys {
    /// Incremental CSI/SS3 decoder; quit remains usable after partial sequences.
    pub fn decode(&mut self, mut byte: u8) -> Option<u8> {
        if self.escape == 1 {
            if matches!(byte, b'[' | b'O') {
                self.escape = 2;
                return None;
            }
            self.escape = 0;
        } else if self.escape == 2 {
            byte = match byte {
                b'A' => b'k',
                b'B' => b'j',
                b'C' => b'\r',
                b'D' => 127,
                b'5' | b'6' => {
                    self.escape = byte;
                    return None;
                }
                b'q' | 3 => byte,
                _ => {
                    self.escape = 0;
                    return None;
                }
            };
            self.escape = 0;
        } else if matches!(self.escape, b'5' | b'6') {
            if byte == b'~' {
                byte = if self.escape == b'6' { b'J' } else { b'K' };
            }
            self.escape = 0;
        }
        if byte == 27 {
            self.escape = 1;
            None
        } else {
            Some(byte)
        }
    }
}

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
