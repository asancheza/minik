pub const CAPACITY: usize = 8192;

pub struct Document {
    pub bytes: [u8; CAPACITY],
    pub len: usize,
    pub cursor: usize,
    pub dirty: bool,
}

impl Default for Document {
    fn default() -> Self {
        Self {
            bytes: [0; CAPACITY],
            len: 0,
            cursor: 0,
            dirty: false,
        }
    }
}

pub fn supported(bytes: &[u8]) -> bool {
    bytes
        .iter()
        .all(|b| matches!(b, b'\n' | b'\t' | 0x20..=0x7e))
}

impl Document {
    pub fn insert(&mut self, byte: u8) -> bool {
        if self.len == CAPACITY || !supported(&[byte]) {
            return false;
        }
        self.bytes
            .copy_within(self.cursor..self.len, self.cursor + 1);
        self.bytes[self.cursor] = byte;
        self.cursor += 1;
        self.len += 1;
        self.dirty = true;
        true
    }

    pub fn backspace(&mut self) {
        if self.cursor != 0 {
            self.cursor -= 1;
            self.delete();
        }
    }

    pub fn delete(&mut self) {
        if self.cursor < self.len {
            self.bytes
                .copy_within(self.cursor + 1..self.len, self.cursor);
            self.len -= 1;
            self.dirty = true;
        }
    }

    pub fn line_start(&self) -> usize {
        self.bytes[..self.cursor]
            .iter()
            .rposition(|b| *b == b'\n')
            .map_or(0, |p| p + 1)
    }

    pub fn vertical(&mut self, down: bool) {
        let start = self.line_start();
        let column = self.cursor - start;
        if down {
            if let Some(end) = self.bytes[self.cursor..self.len]
                .iter()
                .position(|b| *b == b'\n')
            {
                let next = self.cursor + end + 1;
                let width = self.bytes[next..self.len]
                    .iter()
                    .position(|b| *b == b'\n')
                    .unwrap_or(self.len - next);
                self.cursor = next + column.min(width);
            }
        } else if start != 0 {
            let end = start - 1;
            let previous = self.bytes[..end]
                .iter()
                .rposition(|b| *b == b'\n')
                .map_or(0, |p| p + 1);
            self.cursor = previous + column.min(end - previous);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edits_preserve_text_and_capacity() {
        let mut d = Document::default();
        for b in b"abc\nd\nxyz" {
            assert!(d.insert(*b));
        }
        d.cursor = 2;
        d.vertical(true);
        assert_eq!(d.cursor, 5);
        d.vertical(false);
        assert_eq!(d.cursor, 1);
        d.backspace();
        d.delete();
        assert_eq!(&d.bytes[..d.len], b"c\nd\nxyz");
        d.len = CAPACITY;
        assert!(!d.insert(b'x'));
        assert!(!d.insert(27));
        assert!(d.dirty);
    }
}
