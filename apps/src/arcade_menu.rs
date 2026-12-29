//! Bounded upward-opening game selector anchored to the native client's lower edge.
use crate::{
    arcade::Kind,
    graphical_games::{rect, GameKey, Painter, ACCENT, INK},
    wm::Rect,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Native(Kind),
    Mines,
    Tetris,
}
impl Choice {
    pub const ALL: [Self; 13] = [
        Self::Native(Kind::Snake),
        Self::Native(Kind::Sokoban),
        Self::Native(Kind::Breakout),
        Self::Native(Kind::Tiles),
        Self::Native(Kind::Connect4),
        Self::Native(Kind::Sudoku),
        Self::Native(Kind::Prism),
        Self::Native(Kind::Defense),
        Self::Mines,
        Self::Tetris,
        Self::Native(Kind::Chess),
        Self::Native(Kind::Checkers),
        Self::Native(Kind::Solitaire),
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Native(kind) => kind.name(),
            Self::Mines => "Minesweeper",
            Self::Tetris => "Tetris",
        }
    }
    pub fn slug(self) -> &'static str {
        match self {
            Self::Native(kind) => kind.slug(),
            Self::Mines => "mines",
            Self::Tetris => "tetris",
        }
    }
    pub fn index(self) -> usize {
        Self::ALL
            .iter()
            .position(|choice| *choice == self)
            .expect("registered game")
    }
}
pub enum Action {
    None,
    Changed,
    Choose(Choice),
}
pub struct LowerMenu {
    pub open: bool,
    pub selected: usize,
}
impl LowerMenu {
    pub fn new(open: bool, selected: usize) -> Self {
        Self { open, selected }
    }
    pub fn key(&mut self, key: GameKey) -> Action {
        if matches!(key, GameKey::Menu) {
            self.open = !self.open;
            return Action::Changed;
        }
        if !self.open {
            return Action::None;
        }
        self.selected = match key {
            GameKey::Left => (self.selected + Choice::ALL.len() - 1) % Choice::ALL.len(),
            GameKey::Right => (self.selected + 1) % Choice::ALL.len(),
            GameKey::Up | GameKey::Down => {
                let rows = Choice::ALL.len().div_ceil(2);
                let row = (self.selected / 2
                    + if matches!(key, GameKey::Up) {
                        rows - 1
                    } else {
                        1
                    })
                    % rows;
                (row * 2 + self.selected % 2).min(Choice::ALL.len() - 1)
            }
            GameKey::Reveal | GameKey::Drop => return Action::Choose(Choice::ALL[self.selected]),
            _ => return Action::None,
        };
        Action::Changed
    }
    pub fn game_rect(r: Rect) -> Rect {
        rect(r.x, r.y, r.w, (r.h - 44).max(0))
    }
    pub fn bar(r: Rect) -> Rect {
        rect(r.x + 8, r.y + r.h - 36, (r.w - 16).max(0), 28)
    }
    fn rows(r: Rect) -> usize {
        ((r.h - 94) / 32).clamp(1, Choice::ALL.len().div_ceil(2) as i32) as usize
    }
    pub fn popup(r: Rect) -> Option<Rect> {
        if r.w < 240 || r.h < 126 {
            return None;
        }
        let bar = Self::bar(r);
        let h = Self::rows(r) as i32 * 32 + 44;
        Some(rect(bar.x, bar.y - h - 8, bar.w, h))
    }
    fn first(&self, r: Rect) -> usize {
        (self.selected / 2)
            .saturating_sub(Self::rows(r) - 1)
            .min(Choice::ALL.len().div_ceil(2) - Self::rows(r))
    }
    pub fn item(&self, r: Rect, index: usize) -> Option<Rect> {
        let popup = Self::popup(r)?;
        let row = index / 2;
        let first = self.first(r);
        if index >= Choice::ALL.len() || row < first || row >= first + Self::rows(r) {
            return None;
        }
        let w = (popup.w - 24) / 2;
        Some(rect(
            popup.x + 8 + (index % 2) as i32 * w,
            popup.y + 36 + (row - first) as i32 * 32,
            w - 12,
            28,
        ))
    }
    pub fn pointer(&mut self, r: Rect, x: i32, y: i32, pressed: u64) -> Action {
        if pressed & 1 == 0 {
            return Action::None;
        }
        let bar = Self::bar(r);
        if rect(bar.x, bar.y, 112.min(bar.w), bar.h).contains(x, y) {
            return self.key(GameKey::Menu);
        }
        if !self.open {
            return Action::None;
        }
        if let Some(popup) = Self::popup(r) {
            if rect(popup.x + popup.w - 80, popup.y + 4, 32, 24).contains(x, y) {
                return self.key(GameKey::Up);
            }
            if rect(popup.x + popup.w - 40, popup.y + 4, 32, 24).contains(x, y) {
                return self.key(GameKey::Down);
            }
            for index in 0..Choice::ALL.len() {
                if self.item(r, index).is_some_and(|item| item.contains(x, y)) {
                    self.selected = index;
                    return Action::Choose(Choice::ALL[index]);
                }
            }
        }
        self.open = false;
        Action::Changed
    }
    pub fn draw(&self, p: &mut impl Painter, r: Rect, current: Option<Choice>) {
        let bar = Self::bar(r);
        if r.w < 128 || r.h < 48 {
            return;
        }
        p.fill(bar, 0x293447);
        p.fill(rect(bar.x, bar.y, 112.min(bar.w), bar.h), 0x407c82);
        p.text(
            bar.x + 8,
            bar.y + 6,
            if self.open { "Games v" } else { "Games ^" },
            INK,
            12,
        );
        if bar.w >= 320 {
            p.text(
                bar.x + 124,
                bar.y + 6,
                current.map_or("Choose a game", Choice::name),
                ACCENT,
                12,
            );
            p.text(bar.x + bar.w - 76, bar.y + 6, "G: menu", INK, 12);
        }
        if !self.open {
            return;
        }
        let Some(popup) = Self::popup(r) else {
            p.text(r.x + 8, r.y + 8, "Enlarge window to choose", INK, 12);
            return;
        };
        p.fill(popup, 0x171d2b);
        p.text(popup.x + 8, popup.y + 8, "ARCADE", INK, 16);
        p.text(popup.x + popup.w - 72, popup.y + 8, "<", ACCENT, 16);
        p.text(popup.x + popup.w - 32, popup.y + 8, ">", ACCENT, 16);
        for (index, choice) in Choice::ALL.into_iter().enumerate() {
            if let Some(item) = self.item(r, index) {
                p.fill(
                    item,
                    if self.selected == index {
                        0x407c82
                    } else {
                        0x293447
                    },
                );
                p.text(
                    item.x + 8,
                    item.y + 5,
                    choice.name(),
                    if Some(choice) == current { ACCENT } else { INK },
                    12,
                );
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_game_has_bounded_hitbox_at_full_and_compact_sizes() {
        for (w, h) in [(576, 520), (320, 180), (240, 126)] {
            let r = rect(112, 144, w, h);
            let mut menu = LowerMenu::new(true, 0);
            for index in 0..Choice::ALL.len() {
                menu.selected = index;
                let item = menu.item(r, index).unwrap();
                assert!(r.contains(item.x, item.y));
                assert!(r.contains(item.x + item.w - 1, item.y + item.h - 1));
                assert!(item.y + item.h <= LowerMenu::bar(r).y);
                assert!(
                    matches!(menu.pointer(r, item.x + item.w / 2, item.y + 12, 1),
                    Action::Choose(choice) if choice == Choice::ALL[index])
                );
            }
        }
        assert!(LowerMenu::popup(rect(0, 0, 200, 100)).is_none());
    }
    #[test]
    fn lower_toggle_keyboard_selection_and_outside_click_do_not_leak() {
        let r = rect(0, 0, 576, 520);
        let mut menu = LowerMenu::new(false, 0);
        assert!(matches!(menu.pointer(r, 20, 500, 1), Action::Changed));
        assert!(menu.open);
        menu.key(GameKey::Left);
        assert!(matches!(
            menu.key(GameKey::Reveal),
            Action::Choose(Choice::Native(Kind::Solitaire))
        ));
        assert!(matches!(menu.pointer(r, 500, 10, 1), Action::Changed));
        assert!(!menu.open);
    }
}
