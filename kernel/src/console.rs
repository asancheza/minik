use crate::serial;
use minik_abi::{MAX_ARGS, WOULD_BLOCK};

pub struct Input {
    bytes: [u8; MAX_ARGS],
    len: usize,
    read: usize,
    ready: bool,
    cancelled: bool,
    queued: [u8; MAX_ARGS],
    queue_len: usize,
}

impl Input {
    pub const EMPTY: Self = Self {
        bytes: [0; MAX_ARGS],
        len: 0,
        read: 0,
        ready: false,
        cancelled: false,
        queued: [0; MAX_ARGS],
        queue_len: 0,
    };

    pub fn feed(&mut self, byte: u8) {
        self.feed_with(byte, serial::write);
    }

    fn feed_with(&mut self, byte: u8, mut echo: impl FnMut(&[u8])) {
        // A complete unread line must not hide Ctrl-C from an infinite producer.
        if self.ready && byte != 3 {
            if self.queue_len < MAX_ARGS {
                self.queued[self.queue_len] = byte;
                self.queue_len += 1;
            } else {
                echo(b"\x07");
            }
            return;
        }
        match byte {
            3 => {
                *self = Self::EMPTY;
                self.cancelled = true;
                echo(b"^C\n");
            }
            4 => self.ready = true,
            b'\r' | b'\n' => {
                self.bytes[self.len] = b'\n';
                self.len += 1;
                self.ready = true;
                echo(b"\n");
            }
            8 | 127 if self.len != 0 => {
                self.len -= 1;
                echo(b"\x08 \x08");
            }
            b'\t' | 0x20..=0x7e | 0x80..=0xff if self.len < MAX_ARGS - 1 => {
                self.bytes[self.len] = byte;
                self.len += 1;
                echo(&[byte]);
            }
            b'\t' | 0x20..=0xff => echo(b"\x07"),
            _ => {}
        }
    }

    pub fn ready(&self) -> bool {
        self.ready
    }

    pub fn poll(&mut self, next: impl FnMut() -> Option<u8>) {
        self.poll_with(next, serial::write, 64);
    }

    pub fn poll_with(
        &mut self,
        mut next: impl FnMut() -> Option<u8>,
        mut echo: impl FnMut(&[u8]),
        budget: usize,
    ) {
        for _ in 0..budget {
            if self.cancelled {
                break;
            }
            let byte = if !self.ready && self.queue_len != 0 {
                self.queue_byte()
            } else {
                next()
            };
            let Some(byte) = byte else { break };
            self.feed_with(byte, &mut echo);
        }
    }

    pub fn read(&mut self, output: &mut [u8]) -> Result<usize, i64> {
        if !self.ready {
            return Err(WOULD_BLOCK);
        }
        let count = output.len().min(self.len - self.read);
        output[..count].copy_from_slice(&self.bytes[self.read..self.read + count]);
        self.read += count;
        if self.read == self.len {
            self.len = 0;
            self.read = 0;
            self.ready = false;
        }
        Ok(count)
    }

    pub fn take_cancelled(&mut self) -> bool {
        core::mem::take(&mut self.cancelled)
    }

    pub fn can_switch_raw(&self) -> bool {
        !(self.cancelled || self.ready && self.len == self.read)
    }

    pub fn has_bytes(&self) -> bool {
        self.read < self.len || self.queue_len != 0
    }

    pub fn raw_byte(&mut self) -> Option<u8> {
        if self.read == self.len {
            return self.queue_byte();
        }
        let byte = self.bytes[self.read];
        self.read += 1;
        if self.read == self.len {
            self.len = 0;
            self.read = 0;
            self.ready = false;
        }
        Some(byte)
    }

    fn queue_byte(&mut self) -> Option<u8> {
        if self.queue_len == 0 {
            return None;
        }
        let byte = self.queued[0];
        self.queued.copy_within(1..self.queue_len, 0);
        self.queue_len -= 1;
        Some(byte)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eof_short_reads_and_line_editing() {
        let mut input = Input::EMPTY;
        let mut bytes = [0; 8];
        assert_eq!(input.read(&mut bytes), Err(WOULD_BLOCK));
        for b in b"ab\x08c\x04" {
            input.feed(*b);
        }
        assert_eq!(input.read(&mut bytes[..1]), Ok(1));
        assert_eq!(bytes[0], b'a');
        assert_eq!(input.read(&mut bytes), Ok(1));
        assert_eq!(bytes[0], b'c');
        assert_eq!(input.read(&mut bytes), Err(WOULD_BLOCK));
        input.feed(4);
        assert_eq!(input.read(&mut bytes), Ok(0));
        input.feed(b'x');
        input.feed(b'\r');
        assert_eq!(input.read(&mut bytes), Ok(2));
        assert_eq!(&bytes[..2], b"x\n");
    }

    #[test]
    fn bounded_line_and_cancel_discards_input() {
        let mut input = Input::EMPTY;
        for _ in 0..MAX_ARGS + 20 {
            input.feed(b'x');
        }
        input.feed(b'\n');
        let mut bytes = [0; MAX_ARGS];
        assert_eq!(input.read(&mut bytes), Ok(MAX_ARGS));
        assert_eq!(bytes[MAX_ARGS - 1], b'\n');
        input.feed(b'x');
        input.feed(3);
        assert!(input.take_cancelled());
        assert!(!input.take_cancelled());
        assert_eq!(input.read(&mut bytes), Err(WOULD_BLOCK));
    }

    #[test]
    fn mode_boundary_preserves_bytes_and_rejects_pending_eof_or_cancel() {
        let mut input = Input::EMPTY;
        input.feed(b'a');
        input.feed(b'b');
        assert!(input.can_switch_raw());
        assert_eq!(input.raw_byte(), Some(b'a'));
        assert_eq!(input.raw_byte(), Some(b'b'));
        assert_eq!(input.raw_byte(), None);
        input.feed(4);
        assert!(!input.can_switch_raw());
        assert_eq!(input.read(&mut [0; 1]), Ok(0));
        assert!(input.can_switch_raw());
        input.feed(3);
        assert!(!input.can_switch_raw());
    }

    #[test]
    fn cancellation_is_not_hidden_by_unread_lines_or_full_typeahead() {
        let mut input = Input::EMPTY;
        input.feed(b'a');
        input.feed(b'\n');
        for _ in 0..MAX_ARGS + 20 {
            input.feed(b'x');
        }
        input.feed(3);
        assert!(input.take_cancelled());
        assert!(!input.has_bytes());
        assert!(!input.ready());
    }
}
