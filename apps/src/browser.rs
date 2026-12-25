//! Bounded graphical page selection and viewport, independent of networking.
pub const WIDTH: usize = 76;
pub const ROWS: usize = 16;
pub const LINES: usize = 1024;
pub const LINKS: usize = 64;
pub const URL: usize = 1100;
pub const HISTORY: usize = 16;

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
