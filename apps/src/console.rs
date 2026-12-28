//! Bounded ASCII ANSI grid and PS/2 set-1 keyboard translation.
pub const COLS: usize = 80;
pub const ROWS: usize = 24;
pub const HISTORY_ROWS: usize = 64;
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cell {
    pub byte: u8,
    pub fg: u8,
    pub bg: u8,
}
const BLANK: Cell = Cell {
    byte: b' ',
    fg: 7,
    bg: 0,
};
pub struct Scrollback {
    cells: [Cell; COLS * HISTORY_ROWS],
    head: usize,
    count: usize,
    offset: usize,
}
impl Default for Scrollback {
    fn default() -> Self {
        Self {
            cells: [BLANK; COLS * HISTORY_ROWS],
            head: 0,
            count: 0,
            offset: 0,
        }
    }
}
pub const COLORS: [u32; 16] = [
    0x091b29, 0xb84040, 0x50aa70, 0xc8ae50, 0x648ccc, 0xac78bb, 0x60b8bb, 0xdce6eb, 0x607680,
    0xff7070, 0x80dd90, 0xffdc80, 0x90b8ff, 0xe4a0ff, 0x90eeee, 0xffffff,
];
pub struct Grid {
    pub cells: [Cell; COLS * ROWS],
    alternate: [Cell; COLS * ROWS],
    pub x: usize,
    pub y: usize,
    saved: (usize, usize),
    primary_cursor: (usize, usize),
    pub visible: bool,
    pub unsupported: u64,
    fg: u8,
    bg: u8,
    bold: bool,
    inverse: bool,
    top: usize,
    bottom: usize,
    state: u8,
    params: [usize; 16],
    param: usize,
    private: bool,
    invalid: bool,
    alt: bool,
    wrap: bool,
    pending_wrap: bool,
    application_cursor: bool,
    history: Option<&'static mut Scrollback>,
}
impl Default for Grid {
    fn default() -> Self {
        Self {
            cells: [BLANK; COLS * ROWS],
            alternate: [BLANK; COLS * ROWS],
            x: 0,
            y: 0,
            saved: (0, 0),
            primary_cursor: (0, 0),
            visible: true,
            unsupported: 0,
            fg: 7,
            bg: 0,
            bold: false,
            inverse: false,
            top: 0,
            bottom: ROWS - 1,
            state: 0,
            params: [0; 16],
            param: 0,
            private: false,
            invalid: false,
            alt: false,
            wrap: true,
            pending_wrap: false,
            application_cursor: false,
            history: None,
        }
    }
}
impl Grid {
    pub fn input(&self, bytes: &mut [u8]) {
        if self.application_cursor
            && bytes.len() == 3
            && bytes[..2] == *b"\x1b["
            && matches!(bytes[2], b'A'..=b'D' | b'H' | b'F')
        {
            bytes[1] = b'O';
        }
    }

    pub fn attach_history(&mut self, history: &'static mut Scrollback) {
        self.history = Some(history);
    }
    pub fn history_available(&self) -> bool {
        self.history.is_some() && !self.alt
    }
    pub fn view_offset(&self) -> usize {
        if self.alt {
            0
        } else {
            self.history.as_ref().map_or(0, |history| history.offset)
        }
    }
    pub fn scroll_view(&mut self, rows: i32) -> bool {
        if self.alt {
            return false;
        }
        let Some(history) = self.history.as_mut() else {
            return false;
        };
        let before = history.offset;
        history.offset = if rows >= 0 {
            history
                .offset
                .saturating_add(rows as usize)
                .min(history.count)
        } else {
            history.offset.saturating_sub(rows.unsigned_abs() as usize)
        };
        before != history.offset
    }
    pub fn display_cell(&self, index: usize) -> Cell {
        let Some(history) = self.history.as_ref().filter(|_| !self.alt) else {
            return self.cells[index];
        };
        let line = history.count - history.offset + index / COLS;
        if line < history.count {
            let oldest = (history.head + HISTORY_ROWS - history.count) % HISTORY_ROWS;
            history.cells[(oldest + line) % HISTORY_ROWS * COLS + index % COLS]
        } else {
            self.cells[(line - history.count) * COLS + index % COLS]
        }
    }
    pub fn plain_echo(&self, bytes: &[u8]) -> bool {
        self.state == 0
            && self.view_offset() == 0
            && !self.pending_wrap
            && self.x + bytes.len() < COLS
            && bytes.iter().all(|byte| (32..127).contains(byte))
    }
    fn blank(&self) -> Cell {
        let fg = self.fg | if self.bold { 8 } else { 0 };
        Cell {
            byte: b' ',
            fg: if self.inverse { self.bg } else { fg },
            bg: if self.inverse { fg } else { self.bg },
        }
    }
    fn scroll(&mut self, down: bool, count: usize) {
        let count = count.min(self.bottom - self.top + 1);
        let begin = self.top * COLS;
        let end = (self.bottom + 1) * COLS;
        let blank = self.blank();
        if !down && !self.alt && self.top == 0 && self.bottom == ROWS - 1 {
            if let Some(history) = self.history.as_mut() {
                for line in 0..count {
                    let at = history.head * COLS;
                    history.cells[at..at + COLS]
                        .copy_from_slice(&self.cells[line * COLS..(line + 1) * COLS]);
                    history.head = (history.head + 1) % HISTORY_ROWS;
                    history.count = (history.count + 1).min(HISTORY_ROWS);
                    if history.offset != 0 {
                        history.offset = (history.offset + 1).min(history.count);
                    }
                }
            }
        }
        if down {
            self.cells
                .copy_within(begin..end - count * COLS, begin + count * COLS);
            self.cells[begin..begin + count * COLS].fill(blank);
        } else {
            self.cells.copy_within(begin + count * COLS..end, begin);
            self.cells[end - count * COLS..end].fill(blank);
        }
    }
    fn newline(&mut self) {
        if self.y == self.bottom {
            self.scroll(false, 1);
        } else {
            self.y = (self.y + 1).min(ROWS - 1);
        }
    }
    pub fn feed(&mut self, byte: u8, mut reply: impl FnMut(&[u8])) {
        match self.state {
            1 => {
                self.state = 0;
                match byte {
                    b'[' => {
                        self.state = 2;
                        self.params.fill(0);
                        self.param = 0;
                        self.private = false;
                        self.invalid = false;
                    }
                    b']' | b'P' => self.state = 3,
                    b'(' | b')' => self.state = 5,
                    b'7' => self.saved = (self.x, self.y),
                    b'8' => {
                        (self.x, self.y) = self.saved;
                        self.pending_wrap = false;
                    }
                    b'D' => self.newline(),
                    b'E' => {
                        self.x = 0;
                        self.newline();
                    }
                    b'M' => {
                        if self.y == self.top {
                            self.scroll(true, 1);
                        } else {
                            self.y = self.y.saturating_sub(1);
                        }
                    }
                    _ => self.unsupported += 1,
                }
            }
            2 => match byte {
                b'?' if self.param == 0 && self.params[0] == 0 => self.private = true,
                b'0'..=b'9' => {
                    let value = self.params[self.param] * 10 + (byte - b'0') as usize;
                    if value > 9999 {
                        self.invalid = true;
                    } else {
                        self.params[self.param] = value;
                    }
                }
                b';' => {
                    if self.param == 15 {
                        self.invalid = true;
                    } else {
                        self.param += 1;
                    }
                }
                0x40..=0x7e => {
                    self.state = 0;
                    if self.invalid {
                        self.unsupported += 1;
                    } else {
                        self.csi(byte, &mut reply);
                    }
                }
                _ => self.invalid = true,
            },
            3 => {
                if byte == 7 {
                    self.state = 0;
                    self.unsupported += 1;
                } else if byte == 27 {
                    self.state = 4;
                }
            }
            4 => {
                if byte == b'\\' {
                    self.state = 0;
                    self.unsupported += 1;
                } else {
                    self.state = 3;
                }
            }
            5 => {
                self.state = 0;
                if byte != b'B' {
                    self.unsupported += 1;
                }
            }
            _ => match byte {
                27 => self.state = 1,
                b'\r' => {
                    self.x = 0;
                    self.pending_wrap = false;
                }
                b'\n' => {
                    self.x = 0;
                    self.pending_wrap = false;
                    self.newline();
                }
                8 => {
                    self.x = self.x.saturating_sub(1);
                    self.pending_wrap = false;
                }
                b'\t' => {
                    self.x = ((self.x / 8 + 1) * 8).min(COLS - 1);
                    self.pending_wrap = false;
                }
                7 => {}
                0x20..=0x7e => {
                    if self.pending_wrap && self.wrap {
                        self.x = 0;
                        self.newline();
                    }
                    self.cells[self.y * COLS + self.x] = Cell {
                        byte,
                        ..self.blank()
                    };
                    self.pending_wrap = self.x == COLS - 1;
                    self.x = (self.x + 1).min(COLS - 1);
                }
                _ => {
                    self.unsupported += 1;
                }
            },
        }
    }
    fn csi(&mut self, command: u8, reply: &mut impl FnMut(&[u8])) {
        let p = self.params;
        let n = p[0].max(1);
        let blank = self.blank();
        if !matches!(command, b'm' | b'n') {
            self.pending_wrap = false;
        }
        if self.private {
            if command == b'h' || command == b'l' {
                for mode in &p[..=self.param] {
                    match mode {
                        1 => self.application_cursor = command == b'h',
                        25 => self.visible = command == b'h',
                        7 => self.wrap = command == b'h',
                        1049 => {
                            let alt = command == b'h';
                            if alt != self.alt {
                                core::mem::swap(&mut self.cells, &mut self.alternate);
                                if alt {
                                    self.primary_cursor = (self.x, self.y);
                                    self.cells.fill(BLANK);
                                    self.x = 0;
                                    self.y = 0;
                                } else {
                                    (self.x, self.y) = self.primary_cursor;
                                }
                                self.top = 0;
                                self.bottom = ROWS - 1;
                                self.alt = alt;
                            }
                        }
                        _ => self.unsupported += 1,
                    }
                }
            } else {
                self.unsupported += 1;
            }
            return;
        }
        match command {
            b'A' => self.y = self.y.saturating_sub(n),
            b'B' => self.y = (self.y + n).min(ROWS - 1),
            b'C' => self.x = (self.x + n).min(COLS - 1),
            b'D' => self.x = self.x.saturating_sub(n),
            b'E' => {
                self.x = 0;
                self.y = (self.y + n).min(ROWS - 1);
            }
            b'F' => {
                self.x = 0;
                self.y = self.y.saturating_sub(n);
            }
            b'G' | b'`' => self.x = n.min(COLS) - 1,
            b'd' => self.y = n.min(ROWS) - 1,
            b'H' | b'f' => {
                self.y = n.min(ROWS) - 1;
                self.x = p[1].max(1).min(COLS) - 1;
            }
            b'J' => {
                let cursor = self.y * COLS + self.x;
                match p[0] {
                    0 => self.cells[cursor..].fill(blank),
                    1 => self.cells[..=cursor].fill(blank),
                    2 => self.cells.fill(blank),
                    _ => self.unsupported += 1,
                }
            }
            b'K' => {
                let start = self.y * COLS;
                match p[0] {
                    0 => self.cells[start + self.x..start + COLS].fill(blank),
                    1 => self.cells[start..=start + self.x].fill(blank),
                    2 => self.cells[start..start + COLS].fill(blank),
                    _ => self.unsupported += 1,
                }
            }
            b'@' | b'P' | b'X' => {
                let start = self.y * COLS + self.x;
                let end = (self.y + 1) * COLS;
                let count = n.min(COLS - self.x);
                if command == b'@' {
                    self.cells.copy_within(start..end - count, start + count);
                    self.cells[start..start + count].fill(blank);
                } else if command == b'P' {
                    self.cells.copy_within(start + count..end, start);
                    self.cells[end - count..end].fill(blank);
                } else {
                    self.cells[start..start + count].fill(blank);
                }
            }
            b'L' | b'M' if self.y >= self.top && self.y <= self.bottom => {
                let top = self.top;
                self.top = self.y;
                self.scroll(command == b'L', n);
                self.top = top;
            }
            b'S' | b'T' => self.scroll(command == b'T', n),
            b'r' => {
                let top = n.min(ROWS) - 1;
                let bottom = if p[1] == 0 {
                    ROWS - 1
                } else {
                    p[1].min(ROWS) - 1
                };
                if top < bottom {
                    self.top = top;
                    self.bottom = bottom;
                    self.x = 0;
                    self.y = 0;
                } else {
                    self.unsupported += 1;
                }
            }
            b's' => self.saved = (self.x, self.y),
            b'u' => (self.x, self.y) = self.saved,
            b'n' if p[0] == 6 => {
                let mut bytes = [0; 16];
                let mut used = 2;
                bytes[..2].copy_from_slice(b"\x1b[");
                for (number, separator) in [(self.y + 1, b';'), (self.x + 1, b'R')] {
                    if number >= 10 {
                        bytes[used] = b'0' + (number / 10) as u8;
                        used += 1;
                    }
                    bytes[used] = b'0' + (number % 10) as u8;
                    bytes[used + 1] = separator;
                    used += 2;
                }
                reply(&bytes[..used]);
            }
            b'n' if p[0] == 5 => reply(b"\x1b[0n"),
            b'm' => {
                for value in &p[..=self.param] {
                    match value {
                        0 => {
                            self.fg = 7;
                            self.bg = 0;
                            self.bold = false;
                            self.inverse = false;
                        }
                        1 => self.bold = true,
                        22 => self.bold = false,
                        7 => self.inverse = true,
                        27 => self.inverse = false,
                        30..=37 => self.fg = (*value - 30) as u8,
                        40..=47 => self.bg = (*value - 40) as u8,
                        90..=97 => self.fg = (*value - 90 + 8) as u8,
                        100..=107 => self.bg = (*value - 100 + 8) as u8,
                        39 => self.fg = 7,
                        49 => self.bg = 0,
                        _ => self.unsupported += 1,
                    }
                }
            }
            _ => self.unsupported += 1,
        }
    }
}

#[derive(Default)]
pub struct Keyboard {
    left_shift: bool,
    right_shift: bool,
    ctrl: bool,
    caps: bool,
}
impl Keyboard {
    pub fn key(&mut self, code: u64, bytes: &mut [u8; 8]) -> usize {
        let released = code & 128 != 0;
        let key = code & !128;
        match key {
            42 => {
                self.left_shift = !released;
                return 0;
            }
            54 => {
                self.right_shift = !released;
                return 0;
            }
            29 | 0x11d => {
                self.ctrl = !released;
                return 0;
            }
            58 => {
                if !released {
                    self.caps = !self.caps;
                }
                return 0;
            }
            _ if released => return 0,
            _ => {}
        }
        let sequence: &[u8] = match key {
            0x148 => b"\x1b[A",
            0x150 => b"\x1b[B",
            0x14d => b"\x1b[C",
            0x14b => b"\x1b[D",
            0x147 => b"\x1b[H",
            0x14f => b"\x1b[F",
            0x149 => b"\x1b[5~",
            0x151 => b"\x1b[6~",
            0x153 => b"\x1b[3~",
            0x152 => b"\x1b[2~",
            _ => b"",
        };
        if !sequence.is_empty() {
            bytes[..sequence.len()].copy_from_slice(sequence);
            return sequence.len();
        }
        let plain = b"\0\x1b1234567890-=\x7f\tqwertyuiop[]\r\0asdfghjkl;'`\0\\zxcvbnm,./\0*\0 ";
        let shifted = b"\0\x1b!@#$%^&*()_+\x7f\tQWERTYUIOP{}\r\0ASDFGHJKL:\"~\0|ZXCVBNM<>?\0*\0 ";
        let Some(&byte) = plain.get(key as usize) else {
            return 0;
        };
        if byte == 0 {
            return 0;
        }
        bytes[0] = if self.ctrl && byte.is_ascii_alphabetic() {
            byte & 31
        } else if byte.is_ascii_alphabetic() && self.caps {
            if self.left_shift || self.right_shift {
                byte
            } else {
                byte.to_ascii_uppercase()
            }
        } else if self.left_shift || self.right_shift {
            shifted[key as usize]
        } else {
            byte
        };
        1
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    fn feed(grid: &mut Grid, bytes: &[u8]) {
        for &b in bytes {
            grid.feed(b, |_| {});
        }
    }
    #[test]
    fn bounded_history_eviction_and_live_return() {
        let history = std::boxed::Box::leak(std::boxed::Box::new(Scrollback::default()));
        let mut grid = Grid::default();
        grid.attach_history(history);
        for index in 0..100 {
            feed(&mut grid, std::format!("line-{:03}\r\n", index).as_bytes());
        }
        assert!(grid.scroll_view(i32::MAX));
        assert_eq!(grid.view_offset(), HISTORY_ROWS);
        let shown: std::vec::Vec<_> = (0..8).map(|index| grid.display_cell(index).byte).collect();
        assert_eq!(shown, b"line-013");
        grid.scroll_view(-23);
        let anchor = grid.display_cell(7);
        feed(&mut grid, b"next\r\n");
        assert_eq!(grid.display_cell(7), anchor);
        grid.scroll_view(i32::MIN);
        assert_eq!(grid.view_offset(), 0);
        assert_eq!(grid.display_cell(0), grid.cells[0]);
    }
    #[test]
    fn alternate_screen_does_not_capture_or_navigate_history() {
        let history = std::boxed::Box::leak(std::boxed::Box::new(Scrollback::default()));
        let mut grid = Grid::default();
        grid.attach_history(history);
        for _ in 0..40 {
            feed(&mut grid, b"primary\r\n");
        }
        grid.scroll_view(5);
        let before = grid.display_cell(0);
        let count = grid.history.as_ref().unwrap().count;
        feed(&mut grid, b"\x1b[?1049h");
        for _ in 0..100 {
            feed(&mut grid, b"alternate\r\n");
        }
        assert!(!grid.history_available());
        assert!(!grid.scroll_view(23));
        assert_eq!(grid.history.as_ref().unwrap().count, count);
        feed(&mut grid, b"\x1b[?1049l");
        assert_eq!(grid.display_cell(0), before);
    }
    #[test]
    fn application_cursor_input_follows_fragmented_native_output() {
        let mut grid = Grid::default();
        let mut up = *b"\x1b[A";
        grid.input(&mut up);
        assert_eq!(&up, b"\x1b[A");
        feed(&mut grid, b"\x1b[?1h");
        grid.input(&mut up);
        assert_eq!(&up, b"\x1bOA");
        let mut home = *b"\x1b[H";
        grid.input(&mut home);
        assert_eq!(&home, b"\x1bOH");
        let mut page_up = *b"\x1b[5~";
        grid.input(&mut page_up);
        assert_eq!(&page_up, b"\x1b[5~");
        feed(&mut grid, b"\x1b[?1l");
        let mut down = *b"\x1b[B";
        grid.input(&mut down);
        assert_eq!(&down, b"\x1b[B");
        assert_eq!(grid.unsupported, 0);
    }
    #[test]
    fn wrapping_scrolling_and_bounds() {
        let mut g = Grid::default();
        feed(&mut g, &[b'x'; COLS]);
        assert_eq!(g.y, 0);
        feed(&mut g, b"y");
        assert_eq!(g.cells[COLS].byte, b'y');
        for _ in 0..1000 {
            feed(&mut g, b"\nline");
        }
        assert_eq!(g.y, ROWS - 1);
        feed(&mut g, b"\x1b[9999;9999H\x1b[9999P\x1b[9999L\x1b[9999M");
        assert!(g.x < COLS && g.y < ROWS);
    }
    #[test]
    fn dsr_alternate_and_fragmented_sequences() {
        let mut g = Grid::default();
        feed(&mut g, b"shell\x1b[?1049h\x1b[2J\x1b[999;999H");
        let mut response = [0; 16];
        let mut len = 0;
        for &b in b"\x1b[6n" {
            g.feed(b, |bytes| {
                response[..bytes.len()].copy_from_slice(bytes);
                len = bytes.len();
            });
        }
        assert_eq!(&response[..len], b"\x1b[24;80R");
        feed(&mut g, b"\x1b[?1049l");
        assert_eq!(g.cells[0].byte, b's');
        assert_eq!((g.x, g.y), (5, 0));
        feed(&mut g, b"\x1b[999999999999999999999J\x1b]ignored\x07z");
        assert_eq!(g.cells[5].byte, b'z');
        assert_eq!(g.unsupported, 2);
    }
    #[test]
    fn edits_margins_and_colors() {
        let mut g = Grid::default();
        feed(&mut g, b"abc\x1b[1;2H\x1b[P\x1b[@Z");
        assert_eq!(
            core::array::from_fn::<_, 3, _>(|i| g.cells[i].byte),
            *b"aZc"
        );
        feed(&mut g, b"\x1b[31;44m!\x1b[2;3r\x1b[3;1H\n");
        assert_eq!(g.cells[2].fg, 1);
        assert_eq!(g.cells[2].bg, 4);
        assert_eq!(g.cells[0].byte, b'a');
        feed(&mut g, b"\x1b[1;1H\x1b[31;44;1m!\x1b[7m?\x1b[27m.");
        assert_eq!((g.cells[0].fg, g.cells[0].bg), (9, 4));
        assert_eq!((g.cells[1].fg, g.cells[1].bg), (4, 9));
        assert_eq!((g.cells[2].fg, g.cells[2].bg), (9, 4));
    }
    #[test]
    fn keyboard_releases_modifiers_controls_and_arrows() {
        let mut k = Keyboard::default();
        let mut b = [0; 8];
        assert_eq!(k.key(30, &mut b), 1);
        assert_eq!(b[0], b'a');
        assert_eq!(k.key(158, &mut b), 0);
        k.key(42, &mut b);
        k.key(30, &mut b);
        assert_eq!(b[0], b'A');
        k.key(170, &mut b);
        k.key(29, &mut b);
        k.key(46, &mut b);
        assert_eq!(b[0], 3);
        k.key(157, &mut b);
        assert_eq!(k.key(0x148, &mut b), 3);
        assert_eq!(&b[..3], b"\x1b[A");
    }
}
