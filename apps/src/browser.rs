//! Bounded graphical page selection and viewport, independent of networking.
pub const WIDTH: usize = 76;
pub const ROWS: usize = 16;
pub const LINES: usize = 1024;
pub const LINKS: usize = 64;
pub const URL: usize = 1100;
pub const HISTORY: usize = 16;
pub const PREVIEW_LINES: usize = 192;

/// Immutable, bounded source text, separate from the worker-owned DOM.
pub struct Preview {
    pub code: u16,
    pub count: usize,
    pub truncated: bool,
    lines: [[u8; WIDTH]; PREVIEW_LINES],
    lengths: [u8; PREVIEW_LINES],
}
impl Preview {
    pub const fn new(code: u16) -> Self {
        Self {
            code, count: 0, truncated: false,
            lines: [[0; WIDTH]; PREVIEW_LINES],
            lengths: [0; PREVIEW_LINES],
        }
    }
    pub fn push(&mut self, line: &str) {
        if self.count == PREVIEW_LINES {
            self.truncated = true;
            return;
        }
        let length = line.len().min(WIDTH);
        for (target, byte) in self.lines[self.count][..length].iter_mut().zip(line.bytes()) {
            *target = if byte.is_ascii_graphic() || byte == b' ' { byte } else { b'?' };
        }
        self.lengths[self.count] = length as u8;
        self.truncated |= line.len() > WIDTH;
        self.count += 1;
    }
    pub fn line(&self, index: usize) -> &str {
        if index >= self.count { return ""; }
        core::str::from_utf8(&self.lines[index][..self.lengths[index] as usize])
            .expect("ASCII preview")
    }
}

#[derive(Default)]
pub struct View {
    pub scroll: usize,
    pub selected: usize,
}

impl View {
    pub fn scroll_by(&mut self, down: bool, amount: usize, lines: usize) {
        self.scroll = if down {
            self.scroll.saturating_add(amount)
        } else {
            self.scroll.saturating_sub(amount)
        }
        .min(lines.saturating_sub(ROWS));
    }

    pub fn select(&mut self, down: bool, positions: &[usize], lines: usize) {
        self.selected = if down {
            self.selected.saturating_add(1)
        } else {
            self.selected.saturating_sub(1)
        }
        .min(positions.len().saturating_sub(1));
        if let Some(&line) = positions.get(self.selected) {
            if line < self.scroll || line >= self.scroll + ROWS {
                self.scroll = line.saturating_sub(ROWS / 2);
            }
        }
        self.scroll_by(true, 0, lines);
    }

    pub fn restore(&mut self, scroll: usize, selected: usize, lines: usize, links: usize) {
        self.scroll = scroll.min(lines.saturating_sub(ROWS));
        self.selected = selected.min(links.saturating_sub(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_preview_is_ascii_bounded_and_reports_truncation() {
        let mut preview = Preview::new(200);
        preview.push("real page text");
        preview.push("bad\u{00a0}\tinput");
        assert_eq!(preview.line(0), "real page text");
        assert_eq!(preview.line(1), "bad???input");
        for _ in 2..PREVIEW_LINES {
            preview.push("last accepted text");
        }
        assert!(!preview.truncated);
        preview.push("must not overwrite");
        assert!(preview.truncated);
        assert_eq!(preview.line(PREVIEW_LINES - 1), "last accepted text");
        assert_eq!(preview.line(PREVIEW_LINES), "");
    }

    #[test]
    fn selected_links_reveal_their_actual_lines() {
        let mut view = View::default();
        view.select(true, &[0, 50, 99], 100);
        assert_eq!((view.selected, view.scroll), (1, 42));
        view.select(true, &[0, 50, 99], 100);
        assert_eq!((view.selected, view.scroll), (2, 84));
        view.select(false, &[0, 50, 99], 100);
        assert_eq!((view.selected, view.scroll), (1, 42));
        view.select(false, &[0, 50, 99], 100);
        assert_eq!((view.selected, view.scroll), (0, 0));
    }

    #[test]
    fn independent_scrolling_and_back_restore_are_bounded() {
        let mut view = View::default();
        view.scroll_by(true, usize::MAX, 100);
        assert_eq!(view.scroll, 84);
        view.scroll_by(false, ROWS, 100);
        assert_eq!(view.scroll, 68);
        view.restore(68, 63, 10, 2);
        assert_eq!((view.scroll, view.selected), (0, 1));
        view.select(true, &[], 0);
        view.scroll_by(false, usize::MAX, 0);
        assert_eq!((view.scroll, view.selected), (0, 0));
    }
}
