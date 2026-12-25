use crate::buffer::Buffer;
use core::fmt::Write;

pub struct Screen;

pub fn mode(mode: u64) -> crate::Result<()> {
    crate::result(unsafe { crate::raw_syscall(crate::TERMINAL_MODE, mode, 0, 0, 0) }).map(|_| ())
}

pub fn poll_cancel() -> crate::Result<bool> {
    crate::result(unsafe { crate::raw_syscall(crate::TERMINAL_POLL, 0, 0, 0, 0) })
        .map(|value| value != 0)
}

pub fn info() -> crate::Result<crate::TerminalInfo> {
    let mut info = crate::TerminalInfo::default();
    crate::result(unsafe {
        crate::raw_syscall(crate::TERMINAL_INFO, &mut info as *mut _ as u64, 0, 0, 0)
    })?;
    Ok(info)
}

pub fn read_timeout(fd: u64, bytes: &mut [u8], timeout_ms: u64) -> crate::Result<usize> {
    crate::result(unsafe {
        crate::raw_syscall(
            crate::TERMINAL_READ,
            fd,
            bytes.as_mut_ptr() as u64,
            bytes.len() as u64,
            timeout_ms,
        )
    })
}

impl Screen {
    pub fn enter() -> Self {
        crate::require(mode(crate::TERMINAL_RAW), "terminal: raw mode");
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Byte(u8),
    Up,
    Down,
    Right,
    Left,
    PageUp,
    PageDown,
}

impl Keys {
    pub fn decode(&mut self, byte: u8) -> Option<u8> {
        self.decode_key(byte).map(|key| match key {
            Key::Byte(byte) => byte,
            Key::Up => b'k',
            Key::Down => b'j',
            Key::Right => b'\r',
            Key::Left => 127,
            Key::PageUp => b'K',
            Key::PageDown => b'J',
        })
    }

    /// Incremental CSI/SS3 decoder; quit remains usable after partial sequences.
    pub fn decode_key(&mut self, byte: u8) -> Option<Key> {
        if matches!(byte, b'q' | 3) {
            self.escape = 0;
            return Some(Key::Byte(byte));
        }
        if self.escape == 1 {
            if matches!(byte, b'[' | b'O') {
                self.escape = 2;
                return None;
            }
            self.escape = 0;
        } else if self.escape == 2 {
            let key = match byte {
                b'A' => Key::Up,
                b'B' => Key::Down,
                b'C' => Key::Right,
                b'D' => Key::Left,
                b'5' | b'6' => {
                    self.escape = byte;
                    return None;
                }
                _ => {
                    self.escape = 0;
                    return None;
                }
            };
            self.escape = 0;
            return Some(key);
        } else if matches!(self.escape, b'5' | b'6') {
            let page = self.escape;
            self.escape = 0;
            if byte == b'~' {
                return Some(if page == b'6' {
                    Key::PageDown
                } else {
                    Key::PageUp
                });
            }
        }
        if byte == 27 {
            self.escape = 1;
            None
        } else {
            Some(Key::Byte(byte))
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
