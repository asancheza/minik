//! Allocation-free native game widgets. The host owns clipping, input edges and display lifetime.
use crate::{
    game2048::Random,
    mines::{Mines, State, MINE_CELLS, MINE_WIDTH},
    tetris::{Board, HEIGHT, WIDTH},
    wm::Rect,
};

pub trait Painter {
    fn fill(&mut self, rect: Rect, color: u32);
    fn text(&mut self, x: i32, y: i32, text: &str, color: u32, size: u16);
    /// Global logical scanline, or None for a painter that draws whole shapes.
    fn scanline(&self) -> Option<i32> {
        None
    }
}

#[derive(Clone, Copy)]
pub enum GameKey {
    Left,
    Right,
    Up,
    Down,
    Reveal,
    Flag,
    Drop,
    Pause,
    Restart,
    Undo,
    Next,
    Notes,
    Digit(u8),
    Erase,
    Menu,
}

pub(crate) const INK: u32 = 0xe8edf8;
pub(crate) const BACK: u32 = 0x171d2b;
pub(crate) const ACCENT: u32 = 0x57d8c3;

pub(crate) fn rect(x: i32, y: i32, w: i32, h: i32) -> Rect {
    Rect { x, y, w, h }
}

pub(crate) fn number(p: &mut impl Painter, x: i32, y: i32, value: u64) {
    number_size(p, x, y, value, 12);
}

pub(crate) fn number_size(p: &mut impl Painter, x: i32, y: i32, mut value: u64, size: u16) {
    let mut bytes = [b'0'; 20];
    let mut start = 19;
    while value >= 10 {
        bytes[start] = b'0' + (value % 10) as u8;
        value /= 10;
        start -= 1;
    }
    bytes[start] = b'0' + value as u8;
    if let Ok(text) = core::str::from_utf8(&bytes[start..]) {
        p.text(x, y, text, INK, size);
    }
}

pub(crate) fn toolbar(p: &mut impl Painter, r: Rect, state: &str) {
    p.fill(r, BACK);
    p.text(r.x + 8, r.y + 8, "Restart", ACCENT, 12);
    p.text(r.x + 94, r.y + 8, "Pause", ACCENT, 12);
    text_fit(p, rect(r.x + 172, r.y + 8, r.w - 180, 20), state, INK, 12);
}

pub(crate) fn text_fit(p: &mut impl Painter, r: Rect, text: &str, color: u32, size: u16) {
    let count = (r.w / crate::ui::text_advance(size)).max(0) as usize;
    let end = text
        .char_indices()
        .nth(count)
        .map_or(text.len(), |(i, _)| i);
    if end > 0 {
        p.text(r.x, r.y, &text[..end], color, size);
    }
}

pub(crate) fn toolbar_key(r: Rect, x: i32, y: i32, buttons: u64) -> Option<GameKey> {
    if buttons & 1 == 0 || !rect(r.x, r.y, r.w, 32).contains(x, y) {
        return None;
    }
    if x < r.x + 88 {
        Some(GameKey::Restart)
    } else if x < r.x + 166 {
        Some(GameKey::Pause)
    } else {
        None
    }
}

pub struct MinesWidget {
    pub game: Mines,
    pub cursor: usize,
    pub paused: bool,
    pub elapsed_ms: u64,
    random: Random,
    started: bool,
    last_tick: u64,
}

impl MinesWidget {
    pub fn new(now_ms: u64) -> Self {
        Self {
            game: Mines::default(),
            cursor: 0,
            paused: false,
            elapsed_ms: 0,
            random: Random::new(now_ms),
            started: false,
            last_tick: now_ms,
        }
    }

    pub fn restart(&mut self, now_ms: u64) {
        self.game = Mines::default();
        self.cursor = 0;
        self.paused = false;
        self.elapsed_ms = 0;
        self.started = false;
        self.last_tick = now_ms;
    }

    pub fn tick(&mut self, now_ms: u64) -> bool {
        let before = self.elapsed_ms / 1000;
        if self.started && !self.paused && self.game.state == State::Playing {
            self.elapsed_ms = self
                .elapsed_ms
                .saturating_add(now_ms.saturating_sub(self.last_tick));
        }
        self.last_tick = now_ms;
        before != self.elapsed_ms / 1000
    }

    pub fn key(&mut self, key: GameKey, now_ms: u64) -> bool {
        self.tick(now_ms);
        match key {
            GameKey::Restart => self.restart(now_ms),
            GameKey::Pause if self.game.state == State::Playing => self.paused = !self.paused,
            _ if self.paused || self.game.state != State::Playing => return false,
            GameKey::Left if self.cursor % MINE_WIDTH > 0 => self.cursor -= 1,
            GameKey::Right if self.cursor % MINE_WIDTH + 1 < MINE_WIDTH => self.cursor += 1,
            GameKey::Up if self.cursor >= MINE_WIDTH => self.cursor -= MINE_WIDTH,
            GameKey::Down if self.cursor + MINE_WIDTH < MINE_CELLS => self.cursor += MINE_WIDTH,
            GameKey::Flag => self.game.flag(self.cursor),
            GameKey::Reveal | GameKey::Drop => {
                if !self.game.flags[self.cursor] && !self.game.revealed[self.cursor] {
                    self.started = true;
                    self.game.reveal(self.cursor, &mut self.random);
                }
            }
            _ => return false,
        }
        true
    }

    pub(crate) fn layout(r: Rect) -> Option<(Rect, i32)> {
        let cell = ((r.w - 16) / MINE_WIDTH as i32).min((r.h - 116) / MINE_WIDTH as i32);
        (cell >= 12).then(|| {
            (
                rect(r.x + (r.w - cell * 9) / 2, r.y + 68, cell * 9, cell * 9),
                cell,
            )
        })
    }

    pub fn pointer(&mut self, r: Rect, x: i32, y: i32, pressed: u64, now_ms: u64) -> bool {
        if let Some(key) = toolbar_key(r, x, y, pressed) {
            return self.key(key, now_ms);
        }
        if self.paused || self.game.state != State::Playing {
            return false;
        }
        let Some((board, cell)) = Self::layout(r) else {
            return false;
        };
        if pressed & 3 == 0 || !board.contains(x, y) {
            return false;
        }
        self.cursor =
            ((y - board.y) / cell) as usize * MINE_WIDTH + ((x - board.x) / cell) as usize;
        self.key(
            if pressed & 2 != 0 {
                GameKey::Flag
            } else {
                GameKey::Reveal
            },
            now_ms,
        )
    }

    pub fn draw(&self, p: &mut impl Painter, r: Rect) {
        toolbar(
            p,
            r,
            if self.paused {
                "PAUSED"
            } else {
                match self.game.state {
                    State::Playing => "MINES",
                    State::Lost => "MINE HIT",
                    State::Won => "YOU WIN",
                }
            },
        );
        let Some((board, cell)) = Self::layout(r) else {
            p.text(r.x + 8, r.y + 36, "Enlarge window to play", INK, 12);
            return;
        };
        p.text(r.x + 8, r.y + 40, "Flags", INK, 12);
        number(
            p,
            r.x + 50,
            r.y + 40,
            self.game.flags.iter().filter(|v| **v).count() as u64,
        );
        p.text(r.x + 78, r.y + 40, "/ 10   Time", INK, 12);
        number(p, r.x + 164, r.y + 40, self.elapsed_ms / 1000);
        for i in 0..MINE_CELLS {
            let x = board.x + (i % MINE_WIDTH) as i32 * cell;
            let y = board.y + (i / MINE_WIDTH) as i32 * cell;
            let tile = rect(x, y, cell - 2, cell - 2);
            p.fill(
                tile,
                if self.cursor == i {
                    0x407c82
                } else if self.game.revealed[i] {
                    0x293447
                } else {
                    0x536079
                },
            );
            if self.paused {
                continue;
            }
            if self.game.mines[i] && self.game.state != State::Playing {
                p.fill(rect(x + cell / 2 - 3, y + 3, 6, cell - 8), 0xf77777);
                p.fill(rect(x + 3, y + cell / 2 - 3, cell - 8, 6), 0xf77777);
            } else if self.game.flags[i] {
                p.fill(rect(x + cell / 3, y + 3, 2, cell - 7), INK);
                p.fill(rect(x + cell / 3 + 2, y + 3, cell / 2, cell / 3), 0xf9b75e);
            } else if self.game.revealed[i] && self.game.adjacent[i] != 0 {
                let size = if cell < 18 { 8 } else { 12 };
                number_size(
                    p,
                    x + (cell - crate::ui::text_advance(size)) / 2,
                    y + 1,
                    u64::from(self.game.adjacent[i]),
                    size,
                );
            }
        }
        text_fit(
            p,
            rect(r.x + 8, board.y + board.h + 8, r.w - 16, 16),
            "Left: reveal  Right: flag",
            INK,
            12,
        );
        text_fit(
            p,
            rect(r.x + 8, board.y + board.h + 24, r.w - 16, 16),
            "Arrows / Enter / F / P / R",
            INK,
            12,
        );
    }
}

pub struct TetrisWidget {
    pub game: Board,
    pub paused: bool,
    random: Random,
    last_fall: u64,
}

impl TetrisWidget {
    pub(crate) fn layout(r: Rect) -> Option<(Rect, i32)> {
        let cell = ((r.w - 148) / WIDTH as i32).min((r.h - 76) / HEIGHT as i32);
        (cell >= 8).then(|| {
            (
                rect(
                    r.x + (r.w - cell * WIDTH as i32 - 132) / 2,
                    r.y + 44,
                    cell * WIDTH as i32,
                    cell * HEIGHT as i32,
                ),
                cell,
            )
        })
    }
    pub fn new(now_ms: u64) -> Self {
        let mut random = Random::new(now_ms);
        Self {
            game: Board::new(&mut random),
            paused: false,
            random,
            last_fall: now_ms,
        }
    }

    pub fn restart(&mut self, now_ms: u64) {
        self.game = Board::new(&mut self.random);
        self.paused = false;
        self.last_fall = now_ms;
    }

    pub fn tick(&mut self, now_ms: u64) -> bool {
        if self.paused || self.game.lost {
            self.last_fall = now_ms;
            return false;
        }
        let interval = 700u64
            .saturating_sub((self.game.lines / 5).saturating_mul(50))
            .max(100);
        let steps = (now_ms.saturating_sub(self.last_fall) / interval).min(4);
        for _ in 0..steps {
            self.game.step(&mut self.random);
        }
        if steps > 0 {
            self.last_fall = now_ms;
        }
        steps > 0
    }

    pub fn key(&mut self, key: GameKey, now_ms: u64) -> bool {
        match key {
            GameKey::Restart => self.restart(now_ms),
            GameKey::Pause if !self.game.lost => {
                self.paused = !self.paused;
                self.last_fall = now_ms;
            }
            _ if self.paused || self.game.lost => return false,
            GameKey::Left => self.game.move_by(-1),
            GameKey::Right => self.game.move_by(1),
            GameKey::Up => self.game.rotate(),
            GameKey::Down => {
                self.game.step(&mut self.random);
                self.last_fall = now_ms;
            }
            GameKey::Drop | GameKey::Reveal => {
                self.game.drop_piece(&mut self.random);
                self.last_fall = now_ms;
            }
            _ => return false,
        }
        true
    }

    pub fn pointer(&mut self, r: Rect, x: i32, y: i32, pressed: u64, now_ms: u64) -> bool {
        toolbar_key(r, x, y, pressed).is_some_and(|key| self.key(key, now_ms))
    }

    pub fn draw(&self, p: &mut impl Painter, r: Rect) {
        toolbar(
            p,
            r,
            if self.paused {
                "PAUSED"
            } else if self.game.lost {
                "GAME OVER"
            } else {
                "BLOCKS"
            },
        );
        let Some((board, cell)) = Self::layout(r) else {
            p.text(r.x + 8, r.y + 36, "Enlarge window to play", INK, 12);
            return;
        };
        let side = board.x + board.w + 12;
        p.text(side, board.y, "Score", INK, 12);
        number(p, side, board.y + 20, self.game.score);
        p.text(side, board.y + 48, "Lines", INK, 12);
        number(p, side, board.y + 68, self.game.lines);
        for (n, text) in [
            "Left / Right",
            "Up: rotate",
            "Down: fall",
            "Space: drop",
            "P: pause",
            "R: restart",
        ]
        .iter()
        .enumerate()
        {
            p.text(side, board.y + 104 + n as i32 * 20, text, INK, 12);
        }
        let blocks = self
            .game
            .blocks(self.game.x, self.game.y, self.game.rotation);
        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                let active = !self.game.lost && blocks.contains(&(x as i8, y as i8));
                let color = if self.paused {
                    0x293447
                } else if active {
                    0xf9b75e
                } else if self.game.cells[y * WIDTH + x] {
                    ACCENT
                } else {
                    0x293447
                };
                let tile = rect(
                    board.x + x as i32 * cell,
                    board.y + y as i32 * cell,
                    cell - 1,
                    cell - 1,
                );
                p.fill(tile, color);
                if !self.paused && (active || self.game.cells[y * WIDTH + x]) {
                    p.fill(rect(tile.x + 2, tile.y + 2, (cell - 5).max(1), 2), INK);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mines::MINE_COUNT;

    #[test]
    fn safe_first_click_flags_timer_pause_restart_and_edges() {
        let r = rect(10, 20, 340, 420);
        let mut w = MinesWidget::new(7);
        w.key(GameKey::Flag, 10);
        w.key(GameKey::Reveal, 20);
        assert_eq!(w.game.safe_revealed, 0);
        w.key(GameKey::Flag, 30);
        let (board, cell) = MinesWidget::layout(r).unwrap();
        assert!(w.pointer(r, board.x + cell / 2, board.y + cell / 2, 1, 40));
        assert!(!w.game.mines[0]);
        assert!(w.game.safe_revealed > 0);
        w.tick(2040);
        assert_eq!(w.elapsed_ms, 2000);
        w.key(GameKey::Pause, 2040);
        let cursor = w.cursor;
        assert!(!w.pointer(r, 40, 110, 1, 2040));
        assert_eq!(w.cursor, cursor);
        w.tick(6040);
        assert_eq!(w.elapsed_ms, 2000);
        w.key(GameKey::Pause, 6040);
        w.tick(7040);
        assert_eq!(w.elapsed_ms, 3000);
        assert!(!w.pointer(r, 9, 90, 1, 7040));
        w.restart(8000);
        assert_eq!(w.game.safe_revealed, 0);
        assert!(!w.game.flags.iter().any(|v| *v));
        assert_eq!(w.elapsed_ms, 0);
    }

    #[test]
    fn flood_win_loss_and_finished_board_is_immutable() {
        let mut game = Mines::default();
        let mut rng = Random::new(8);
        game.reveal(40, &mut rng);
        for i in 0..MINE_CELLS {
            if !game.mines[i] {
                game.reveal(i, &mut rng);
            }
        }
        assert_eq!(game.state, State::Won);
        assert_eq!(game.safe_revealed, MINE_CELLS - MINE_COUNT);
        let before = game.revealed;
        game.reveal(usize::MAX, &mut rng);
        game.flag(1);
        assert_eq!(game.revealed, before);
        let mut game = Mines::default();
        game.reveal(0, &mut rng);
        let mine = game.mines.iter().position(|v| *v).unwrap();
        game.reveal(mine, &mut rng);
        assert_eq!(game.state, State::Lost);
        let safe = game.safe_revealed;
        game.reveal(1, &mut rng);
        assert_eq!(game.safe_revealed, safe);
    }

    #[test]
    fn first_click_safe_for_every_cell_and_flood_preserves_flags() {
        for first in 0..MINE_CELLS {
            let mut rng = Random::new(first as u64);
            let mut game = Mines::default();
            game.reveal(first, &mut rng);
            assert!(!game.mines[first]);
            assert!(game.revealed[first]);
            assert_eq!(game.mines.iter().filter(|v| **v).count(), MINE_COUNT);
        }
        let mut rng = Random::new(5);
        let mut preview = Mines::default();
        preview.reveal(0, &mut rng);
        let flagged = (1..MINE_CELLS).find(|i| !preview.mines[*i]).unwrap();
        let mut rng = Random::new(5);
        let mut game = Mines::default();
        game.flag(flagged);
        game.reveal(0, &mut rng);
        for i in 0..MINE_CELLS {
            if !game.mines[i] && i != flagged {
                game.reveal(i, &mut rng);
            }
        }
        assert!(game.flags[flagged]);
        assert!(!game.revealed[flagged]);
        assert_eq!(game.state, State::Playing);
        game.flag(flagged);
        game.reveal(flagged, &mut rng);
        assert_eq!(game.state, State::Won);
    }

    #[test]
    fn gravity_pause_drop_restart_and_no_resume_burst() {
        let mut w = TetrisWidget::new(1);
        let initial = w.game.y;
        assert!(!w.tick(699));
        assert!(w.tick(701));
        assert_eq!(w.game.y, initial + 1);
        w.key(GameKey::Pause, 702);
        assert!(!w.tick(10000));
        w.key(GameKey::Pause, 10001);
        assert!(!w.tick(10002));
        w.key(GameKey::Drop, 10003);
        assert_eq!(w.game.cells.iter().filter(|v| **v).count(), 4);
        w.game.lost = true;
        assert!(!w.key(GameKey::Drop, 10004));
        w.restart(11000);
        assert!(!w.game.lost);
        assert!(!w.game.cells.iter().any(|v| *v));
        assert_eq!(w.game.score, 0);
    }
}
