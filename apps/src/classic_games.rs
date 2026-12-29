//! Native Arcade views. Layout is recomputed from the same client rectangle
//! for both painting and hit testing; resizing never touches the models.
use crate::{
    arcade::{Arcade, Game, Kind},
    board_games::Direction,
    chess,
    graphical_games::{number, number_size, rect, text_fit, GameKey, Painter, ACCENT, INK},
    solitaire::{self, Place},
    wm::Rect,
};
mod chess_pieces;

pub fn is_classic(kind: Kind) -> bool {
    matches!(kind, Kind::Chess | Kind::Checkers | Kind::Solitaire)
}

pub struct Layout {
    pub board: Rect,
    pub cell: i32,
    card_h: i32,
    gap: i32,
}
impl Layout {
    pub fn square(&self, at: usize) -> Rect {
        rect(
            self.board.x + (at % 8) as i32 * self.cell,
            self.board.y + (at / 8) as i32 * self.cell,
            self.cell,
            self.cell,
        )
    }
    fn top(&self, slot: usize) -> Rect {
        rect(
            self.board.x + slot as i32 * (self.cell + 6),
            self.board.y,
            self.cell,
            self.card_h,
        )
    }
    pub fn card(&self, col: usize, row: usize) -> Rect {
        rect(
            self.board.x + col as i32 * (self.cell + 6),
            self.board.y + self.card_h + 16 + row as i32 * self.gap,
            self.cell,
            self.card_h,
        )
    }
    pub fn hit(&self, b: &solitaire::Board, x: i32, y: i32) -> Option<usize> {
        for col in 0..7 {
            if self.top(col).contains(x, y) {
                return Some(col);
            }
            for row in (0..usize::from(b.lengths[col]).max(1)).rev() {
                if self.card(col, row).contains(x, y) {
                    return Some(7 + col * 19 + row);
                }
            }
        }
        None
    }
}

pub fn layout(a: &Arcade, r: Rect) -> Option<Layout> {
    if let Game::Solitaire(b) = &a.game {
        let rows = i32::from(*b.lengths.iter().max().unwrap_or(&1)).max(1);
        let available = r.h - 126;
        let h = (((r.w - 52) / 7) * 7 / 5).min((available - 16 - (rows - 1) * 8) / 2);
        let w = h * 5 / 7;
        if w < 22 || h < 30 {
            return None;
        }
        let gap = if rows <= 1 {
            h / 3
        } else {
            (h / 3).min((available - 16 - 2 * h) / (rows - 1))
        };
        let width = w * 7 + 36;
        Some(Layout {
            board: rect(
                r.x + (r.w - width) / 2,
                r.y + 70,
                width,
                2 * h + 16 + (rows - 1) * gap,
            ),
            cell: w,
            card_h: h,
            gap,
        })
    } else {
        if r.w < 240 {
            return None;
        }
        let cell = ((r.w - 16) / 8).min((r.h - 166) / 8);
        if cell < 18 {
            return None;
        }
        Some(Layout {
            board: rect(r.x + (r.w - cell * 8) / 2, r.y + 76, cell * 8, cell * 8),
            cell,
            card_h: 0,
            gap: 0,
        })
    }
}

fn direction(key: GameKey) -> Option<Direction> {
    match key {
        GameKey::Left => Some(Direction::Left),
        GameKey::Right => Some(Direction::Right),
        GameKey::Up => Some(Direction::Up),
        GameKey::Down => Some(Direction::Down),
        _ => None,
    }
}
fn place(cursor: usize) -> Option<Place> {
    match cursor {
        1 => Some(Place::Waste),
        3..=6 => Some(Place::Foundation(cursor - 3)),
        7..=139 => Some(Place::Column((cursor - 7) / 19, (cursor - 7) % 19)),
        _ => None,
    }
}

pub fn key(a: &mut Arcade, key: GameKey) -> bool {
    if a.paused {
        return false;
    }
    if matches!(key, GameKey::Next | GameKey::Notes) {
        match &mut a.game {
            Game::Chess(b) => b.toggle_mode(),
            Game::Checkers(b) => b.toggle_mode(),
            _ => return false,
        }
        a.notice = "";
        return true;
    }
    if a.finished() {
        return false;
    }
    if let Game::Solitaire(b) = &mut a.game {
        let cur = a.cursor.min(139);
        if let Some(dir) = direction(key) {
            a.cursor = if cur < 7 {
                match dir {
                    Direction::Left => cur.saturating_sub(1),
                    Direction::Right => (cur + 1).min(6),
                    Direction::Down => 7 + cur * 19 + usize::from(b.hidden[cur]),
                    _ => cur,
                }
            } else {
                let (c, row) = ((cur - 7) / 19, (cur - 7) % 19);
                let nc = match dir {
                    Direction::Left => c.saturating_sub(1),
                    Direction::Right => (c + 1).min(6),
                    _ => c,
                };
                let nr = match dir {
                    Direction::Up if row > usize::from(b.hidden[c]) => row - 1,
                    Direction::Up => {
                        a.cursor = c;
                        return true;
                    }
                    Direction::Down => row + 1,
                    _ => row,
                };
                let nr = nr
                    .min(usize::from(b.lengths[nc]).saturating_sub(1))
                    .max(usize::from(b.hidden[nc]));
                7 + nc * 19 + nr
            };
            return true;
        }
        match key {
            GameKey::Drop => {
                a.notice = "";
                b.draw()
            }
            GameKey::Reveal if cur == 0 => {
                a.notice = "";
                b.draw()
            }
            GameKey::Reveal => {
                if let Some(at) = place(cur) {
                    a.notice = b.select(at);
                    true
                } else {
                    false
                }
            }
            GameKey::Flag => {
                let source = b.selected.or_else(|| place(cur));
                if source.is_some_and(|from| b.to_foundation(from)) {
                    a.notice = "";
                } else {
                    a.notice = "Foundation needs next rank, same suit";
                }
                true
            }
            GameKey::Erase => {
                b.selected = None;
                a.notice = "";
                true
            }
            _ => false,
        }
    } else {
        if let Some(dir) = direction(key) {
            if let Some(next) = dir.move_cell(a.cursor, 8, 8) {
                a.cursor = next;
                return true;
            }
            return false;
        }
        match &mut a.game {
            Game::Chess(b) => match key {
                GameKey::Digit(d) if (1..=4).contains(&d) => {
                    b.promotion = [chess::QUEEN, chess::ROOK, chess::BISHOP, chess::KNIGHT]
                        [usize::from(d - 1)];
                    true
                }
                GameKey::Reveal | GameKey::Drop => {
                    a.notice = b.select(a.cursor);
                    true
                }
                GameKey::Erase => {
                    b.selected = None;
                    a.notice = "";
                    true
                }
                _ => false,
            },
            Game::Checkers(b) => match key {
                GameKey::Reveal | GameKey::Drop => {
                    a.notice = b.select(a.cursor);
                    true
                }
                GameKey::Erase => {
                    b.selected = b.position.chain;
                    a.notice = "";
                    true
                }
                _ => false,
            },
            _ => false,
        }
    }
}

fn mode_button(r: Rect) -> Rect {
    rect(r.x + 8, r.y + 36, (r.w - 16).min(280), 26)
}
pub fn pointer(a: &mut Arcade, r: Rect, x: i32, y: i32, pressed: u64) -> bool {
    if pressed & 1 == 0 || a.paused {
        return false;
    }
    if a.kind != Kind::Solitaire && mode_button(r).contains(x, y) {
        return key(a, GameKey::Next);
    }
    let Some(l) = layout(a, r) else {
        return false;
    };
    if a.kind == Kind::Chess {
        let y0 = l.board.y + l.board.h + 8;
        for i in 0..4 {
            if rect(r.x + 8 + i * 52, y0, 48, 22).contains(x, y) {
                return key(a, GameKey::Digit(i as u8 + 1));
            }
        }
    }
    if a.finished() {
        return false;
    }
    if let Game::Solitaire(b) = &a.game {
        if let Some(at) = l.hit(b, x, y) {
            a.cursor = at;
            return key(a, GameKey::Reveal);
        }
    } else if l.board.contains(x, y) {
        a.cursor = ((y - l.board.y) / l.cell * 8 + (x - l.board.x) / l.cell) as usize;
        return key(a, GameKey::Reveal);
    }
    false
}

fn outline(p: &mut impl Painter, r: Rect, color: u32) {
    p.fill(rect(r.x, r.y, r.w, 2), color);
    p.fill(rect(r.x, r.y + r.h - 2, r.w, 2), color);
    p.fill(rect(r.x, r.y, 2, r.h), color);
    p.fill(rect(r.x + r.w - 2, r.y, 2, r.h), color);
}
pub fn label(p: &mut impl Painter, r: Rect, y: i32, text: &str, color: u32) {
    text_fit(p, rect(r.x + 8, y, r.w - 16, 16), text, color, 12);
}
fn card(p: &mut impl Painter, r: Rect, value: Option<u8>, selected: bool, back: bool, strip: i32) {
    p.fill(
        r,
        if back {
            0x354879
        } else if value.is_some() {
            0xf2eee2
        } else {
            0x293447
        },
    );
    if selected {
        outline(p, r, ACCENT);
    }
    if back {
        p.fill(rect(r.x + 4, r.y + 4, (r.w - 8).max(1), 2), ACCENT);
    } else if let Some(value) = value {
        let rank = [
            "A", "2", "3", "4", "5", "6", "7", "8", "9", "10", "J", "Q", "K",
        ][usize::from(solitaire::rank(value) - 1)];
        let size = if r.w < 36 || strip < 14 { 8 } else { 12 };
        let y = r.y + if strip >= i32::from(size) + 2 { 2 } else { 0 };
        let color = if solitaire::red(value) {
            0xb63e4e
        } else {
            0x171d2b
        };
        p.text(r.x + 3, y, rank, color, size);
        p.text(
            r.x + r.w - 10,
            y,
            ["C", "H", "D", "S"][solitaire::suit(value)],
            color,
            8,
        );
    }
}

pub fn draw(a: &Arcade, p: &mut impl Painter, r: Rect) {
    let Some(l) = layout(a, r) else {
        label(p, r, r.y + 40, "Enlarge window to play", INK);
        return;
    };
    let (cells, selected) = match &a.game {
        Game::Chess(b) => {
            p.fill(mode_button(r), 0x293447);
            label(p, r, r.y + 41, b.mode.label(), ACCENT);
            (Some(&b.position.cells), b.selected)
        }
        Game::Checkers(b) => {
            p.fill(mode_button(r), 0x293447);
            label(p, r, r.y + 41, b.mode.label(), ACCENT);
            (Some(&b.position.cells), b.selected)
        }
        Game::Solitaire(b) => {
            label(p, r, r.y + 40, "Draw 1 / recycle stock   Moves", ACCENT);
            if r.w >= 320 {
                number(p, r.x + r.w - 48, r.y + 40, u64::from(b.moves));
            }
            card(
                p,
                l.top(0),
                None,
                a.cursor == 0,
                b.stock_count() > 0,
                l.card_h,
            );
            if b.stock_count() > 0 {
                number_size(
                    p,
                    l.top(0).x + 4,
                    l.top(0).y + l.card_h / 2,
                    b.stock_count() as u64,
                    8,
                );
            }
            card(
                p,
                l.top(1),
                b.waste_top(),
                a.cursor == 1 || b.selected == Some(Place::Waste),
                a.paused,
                l.card_h,
            );
            for (slot, text) in [(0, "Stock"), (1, "Waste")] {
                text_fit(
                    p,
                    rect(l.top(slot).x, l.top(slot).y + l.card_h + 2, l.cell, 12),
                    text,
                    INK,
                    8,
                );
            }
            for i in 0..4 {
                card(
                    p,
                    l.top(i + 3),
                    b.card(Place::Foundation(i)),
                    a.cursor == i + 3 || b.selected == Some(Place::Foundation(i)),
                    a.paused,
                    l.card_h,
                );
                p.text(
                    l.top(i + 3).x + 3,
                    l.top(i + 3).y + l.card_h - 12,
                    ["C", "H", "D", "S"][i],
                    ACCENT,
                    8,
                );
            }
            for c in 0..7 {
                if b.lengths[c] == 0 {
                    card(
                        p,
                        l.card(c, 0),
                        None,
                        a.cursor == 7 + c * 19,
                        false,
                        l.card_h,
                    );
                }
                for row in 0..usize::from(b.lengths[c]) {
                    card(
                        p,
                        l.card(c, row),
                        Some(b.columns[c][row]),
                        a.cursor == 7 + c * 19 + row || b.selected == Some(Place::Column(c, row)),
                        a.paused || row < usize::from(b.hidden[c]),
                        if row + 1 < usize::from(b.lengths[c]) {
                            l.gap
                        } else {
                            l.card_h
                        },
                    );
                }
            }
            let help = r.y + r.h - 48;
            label(
                p,
                r,
                help,
                "Click source, then target / F: foundation",
                ACCENT,
            );
            label(
                p,
                r,
                help + 16,
                "Arrows + Enter / Space: stock / X: cancel",
                INK,
            );
            label(p, r, help + 32, a.notice, 0xf9b75e);
            return;
        }
        _ => return,
    };
    let cells = cells.expect("board game");
    if a.kind == Kind::Chess {
        p.fill(
            rect(l.board.x - 4, l.board.y - 2, l.board.w + 8, l.board.h + 8),
            0x111a27,
        );
        p.fill(
            rect(l.board.x - 3, l.board.y - 3, l.board.w + 6, l.board.h + 6),
            0x374b60,
        );
    }
    for (i, piece) in cells.iter().enumerate() {
        let tile = l.square(i);
        let light = (i / 8 + i % 8) % 2 == 0;
        let background = if a.kind == Kind::Chess {
            if selected == Some(i) {
                0x73999d
            } else if light {
                0xbdccd4
            } else {
                0x536e80
            }
        } else {
            if light {
                0x9cae9b
            } else {
                0x41645c
            }
        };
        p.fill(tile, background);
        if selected == Some(i) {
            outline(p, tile, 0xf9b75e);
        } else if a.cursor == i {
            outline(p, tile, ACCENT);
        }
        if a.kind == Kind::Chess && l.cell >= 30 {
            let ink = if light { 0x35485d } else { 0xd8e5ee };
            if i % 8 == 0 {
                p.text(
                    tile.x + 2,
                    tile.y + 1,
                    ["8", "7", "6", "5", "4", "3", "2", "1"][i / 8],
                    ink,
                    8,
                );
            }
            if i / 8 == 7 {
                p.text(
                    tile.x + 2,
                    tile.y + tile.h - 11,
                    ["a", "b", "c", "d", "e", "f", "g", "h"][i % 8],
                    ink,
                    8,
                );
            }
        }
        if a.paused || *piece == 0 {
            continue;
        }
        if a.kind == Kind::Chess {
            let inset = (l.cell / 12).max(2);
            chess_pieces::draw(
                p,
                rect(
                    tile.x + inset,
                    tile.y + inset,
                    tile.w - inset * 2,
                    tile.h - inset * 2,
                ),
                *piece,
                background,
            );
            continue;
        }
        let inset = (l.cell / 7).max(3);
        let token = rect(
            tile.x + inset,
            tile.y + inset,
            tile.w - inset * 2,
            tile.h - inset * 2,
        );
        let color = if *piece > 0 { 0xf2eee2 } else { 0x171d2b };
        crate::arcade::disc(
            p,
            tile.x + l.cell / 2,
            tile.y + l.cell / 2,
            token.w / 2,
            color,
        );
        let ink = if *piece > 0 { 0x171d2b } else { 0xf2eee2 };
        let text = if piece.abs() == 2 { "K" } else { "o" };
        let size = if l.cell < 30 {
            8
        } else if l.cell < 48 {
            12
        } else {
            24
        };
        p.text(
            tile.x + (l.cell - crate::ui::text_advance(size)) / 2,
            tile.y + (l.cell - i32::from(size)) / 2,
            text,
            ink,
            size,
        );
    }
    let help = l.board.y + l.board.h + 8;
    if let Game::Chess(b) = &a.game {
        for (i, (value, digit)) in [
            (chess::QUEEN, "1"),
            (chess::ROOK, "2"),
            (chess::BISHOP, "3"),
            (chess::KNIGHT, "4"),
        ]
        .iter()
        .enumerate()
        {
            let button = rect(r.x + 8 + i as i32 * 52, help, 48, 22);
            let background = if b.promotion == *value {
                0x407c82
            } else {
                0x293447
            };
            p.fill(button, background);
            p.text(button.x + 5, button.y + 3, digit, INK, 12);
            chess_pieces::draw(
                p,
                rect(button.x + 22, button.y + 1, 20, 20),
                *value * b.position.turn,
                background,
            );
        }
        label(
            p,
            r,
            help + 26,
            "N: mode / Arrows + Enter / X: clear",
            ACCENT,
        );
        label(
            p,
            r,
            help + 44,
            if a.notice.is_empty() {
                "Promotion: choose 1-4, then move"
            } else {
                a.notice
            },
            INK,
        );
    } else {
        label(
            p,
            r,
            help,
            "N/click mode / Arrows + Enter / X: cancel",
            ACCENT,
        );
        label(
            p,
            r,
            help + 18,
            "American 8x8 / captures and chains required",
            INK,
        );
        label(p, r, help + 36, a.notice, 0xf9b75e);
    }
    // Wide desktops keep the square board undistorted and use the spare side
    // space for a readable legend rather than stretching pieces.
    if l.board.x - r.x >= 160 {
        let side = rect(r.x, r.y, l.board.x - r.x - 8, r.h);
        label(p, side, l.board.y, a.kind.name(), ACCENT);
        for (n, text) in [
            "White: bottom",
            "Black: top",
            "P: pause / resume",
            "R: new game",
            "G: game selector",
        ]
        .iter()
        .enumerate()
        {
            label(p, side, l.board.y + 28 + n as i32 * 20, text, INK);
        }
        if a.kind == Kind::Chess {
            let width = (side.w - 16) / 2;
            for (i, (piece, name)) in [
                (chess::KING, "King"),
                (chess::QUEEN, "Queen"),
                (chess::ROOK, "Rook"),
                (chess::BISHOP, "Bishop"),
                (chess::KNIGHT, "Knight"),
                (chess::PAWN, "Pawn"),
            ]
            .into_iter()
            .enumerate()
            {
                let x = side.x + 8 + (i % 2) as i32 * width;
                let y = l.board.y + 148 + (i / 2) as i32 * 28;
                chess_pieces::draw(p, rect(x, y, 22, 22), piece, 0x171d2b);
                p.text(x + 27, y + 4, name, INK, if width < 100 { 8 } else { 12 });
            }
        }
    }
}
