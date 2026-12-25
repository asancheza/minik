#[derive(Default)]
pub struct Parser {
    mouse: [u8; 3],
    count: usize,
    extended: bool,
    pause: u8,
    pub errors: u64,
}

#[derive(Debug, PartialEq)]
pub enum Event {
    Key(u64),
    Mouse(i64, i64, u64),
    Loss,
}

impl Parser {
    pub fn reset(&mut self) {
        self.count = 0;
        self.extended = false;
        self.pause = 0;
    }

    pub fn loss(&mut self) -> Event {
        self.reset();
        self.errors = self.errors.saturating_add(1);
        Event::Loss
    }

    pub fn byte(&mut self, aux: bool, value: u8) -> Option<Event> {
        if !aux {
            if self.pause != 0 {
                self.pause -= 1;
                return None;
            }
            if value == 0xe1 {
                self.extended = false;
                self.pause = 5;
                return None;
            }
            if value == 0xe0 {
                self.extended = true;
                return None;
            }
            if value == 0 || value == 255 {
                return Some(self.loss());
            }
            let code = u64::from(value) | if self.extended { 256 } else { 0 };
            self.extended = false;
            return Some(Event::Key(code));
        }
        if self.count == 0 && value & 8 == 0 {
            return Some(self.loss());
        }
        self.mouse[self.count] = value;
        self.count += 1;
        if self.count != 3 {
            return None;
        }
        self.count = 0;
        let [flags, x, y] = self.mouse;
        if flags & 0xc0 != 0 {
            return Some(self.loss());
        }
        let dx = i64::from(x) - if flags & 16 != 0 { 256 } else { 0 };
        let dy = i64::from(y) - if flags & 32 != 0 { 256 } else { 0 };
        Some(Event::Mouse(dx, -dy, u64::from(flags & 7)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn signed_mouse_and_buttons() {
        let mut p = Parser::default();
        assert_eq!(p.byte(true, 0x39), None);
        assert_eq!(p.byte(true, 0xfe), None);
        assert_eq!(p.byte(true, 0xfd), Some(Event::Mouse(-2, 3, 1)));
        assert_eq!(p.byte(true, 8), None);
        assert_eq!(p.byte(true, 1), None);
        assert_eq!(p.byte(true, 2), Some(Event::Mouse(1, -2, 0)));
    }
    #[test]
    fn sync_overflow_and_errors() {
        let mut p = Parser::default();
        assert_eq!(p.byte(true, 0), Some(Event::Loss));
        p.byte(true, 0xc8);
        p.byte(true, 0);
        assert_eq!(p.byte(true, 0), Some(Event::Loss));
        assert_eq!(p.errors, 2);
        p.byte(true, 8);
        p.loss();
        assert_eq!(p.byte(true, 8), None);
        assert_eq!(p.byte(true, 2), None);
        assert_eq!(p.byte(true, 0), Some(Event::Mouse(2, 0, 0)));
    }
    #[test]
    fn interleaved_keys_and_mouse() {
        let mut p = Parser::default();
        p.byte(true, 8);
        p.byte(false, 0xe0);
        assert_eq!(p.byte(false, 0xcb), Some(Event::Key(0x1cb)));
        p.byte(true, 4);
        assert_eq!(p.byte(true, 5), Some(Event::Mouse(4, -5, 0)));
        p.byte(false, 0xe1);
        for b in [0x1d, 0x45, 0xe1, 0x9d, 0xc5] {
            assert_eq!(p.byte(false, b), None);
        }
        assert_eq!(p.byte(false, 1), Some(Event::Key(1)));
    }
}
