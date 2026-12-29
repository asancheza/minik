extern crate std;
use crate::{
    arcade::{Arcade, Game, Kind, SavedGames},
    arcade_menu::{Choice, LowerMenu},
    classic_games, defense,
    graphical_games::{rect, GameKey, MinesWidget, Painter, TetrisWidget},
    wm::Rect,
};
use std::{string::String, vec::Vec};

struct Probe {
    bounds: Rect,
    shapes: Vec<(Rect, u32)>,
    labels: Vec<String>,
    texts: Vec<Rect>,
}
impl Probe {
    fn new(bounds: Rect) -> Self {
        Self {
            bounds,
            shapes: Vec::new(),
            labels: Vec::new(),
            texts: Vec::new(),
        }
    }
}
impl Painter for Probe {
    fn fill(&mut self, r: Rect, color: u32) {
        assert!(r.w > 0 && r.h > 0, "invalid shape {r:?}");
        assert!(
            self.bounds.contains(r.x, r.y) && self.bounds.contains(r.x + r.w - 1, r.y + r.h - 1),
            "shape {r:?} outside {:?}",
            self.bounds
        );
        self.shapes.push((r, color));
    }
    fn text(&mut self, x: i32, y: i32, text: &str, _: u32, size: u16) {
        let w = text.chars().count() as i32 * crate::ui::text_advance(size);
        assert!(
            x >= self.bounds.x
                && x + w <= self.bounds.x + self.bounds.w
                && y >= self.bounds.y
                && y + i32::from(size) <= self.bounds.y + self.bounds.h,
            "text {text:?} at {x},{y} ({size}) outside {:?}",
            self.bounds
        );
        self.labels.push(String::from(text));
        self.texts.push(rect(x, y, w, i32::from(size)));
    }
}

#[test]
fn all_thirteen_scanline_painters_match_whole_shape_pixels_at_both_scales() {
    struct Raster {
        r: Rect,
        scale: i32,
        line: Option<i32>,
        pixels: Vec<u32>,
    }
    impl Raster {
        fn new(r: Rect, scale: i32) -> Self {
            Self {
                r,
                scale,
                line: None,
                pixels: std::vec![0;(r.w*r.h*scale*scale) as usize],
            }
        }
    }
    impl Painter for Raster {
        fn fill(&mut self, r: Rect, color: u32) {
            let top = r.y.max(self.r.y).max(self.line.unwrap_or(r.y));
            let bottom = (r.y + r.h)
                .min(self.r.y + self.r.h)
                .min(self.line.map_or(r.y + r.h, |y| y + 1));
            for y in (top - self.r.y) * self.scale..(bottom - self.r.y) * self.scale {
                for x in (r.x.max(self.r.x) - self.r.x) * self.scale
                    ..((r.x + r.w).min(self.r.x + self.r.w) - self.r.x) * self.scale
                {
                    self.pixels[(y * self.r.w * self.scale + x) as usize] = color;
                }
            }
        }
        fn text(&mut self, _: i32, _: i32, _: &str, _: u32, _: u16) {}
        fn scanline(&self) -> Option<i32> {
            self.line
        }
    }
    let r = rect(23, 39, 360, 360);
    for choice in Choice::ALL {
        let mut a = if let Choice::Native(kind) = choice {
            Some(Arcade::new(kind, 0))
        } else {
            None
        };
        if let Some(game) = &mut a {
            game.paused = false;
            if let Game::Defense(b) = &mut game.game {
                for cell in [2, 10, 69] {
                    b.place(cell).unwrap();
                }
                b.begin();
                b.tick();
            }
        }
        let mut mines = MinesWidget::new(1);
        mines.cursor = 40;
        mines.key(GameKey::Reveal, 2);
        let tetris = TetrisWidget::new(1);
        let draw = |p: &mut Raster| match choice {
            Choice::Native(_) => a.as_ref().unwrap().draw(p, r),
            Choice::Mines => mines.draw(p, r),
            Choice::Tetris => tetris.draw(p, r),
        };
        for scale in [1, 2] {
            let mut whole = Raster::new(r, scale);
            draw(&mut whole);
            let mut rows = Raster::new(r, scale);
            for y in r.y..r.y + r.h {
                rows.line = Some(y);
                draw(&mut rows);
            }
            assert_eq!(whole.pixels, rows.pixels, "{} scale {scale}", choice.slug());
        }
    }
}

#[test]
fn all_thirteen_views_paint_inside_client_and_pointer_uses_painted_geometry() {
    for (w, h) in [(576, 476), (1180, 680), (360, 360), (320, 320)] {
        let r = rect(37, 53, w, h);
        for kind in Kind::ALL {
            let mut a = Arcade::new(kind, 42);
            a.paused = false;
            let (board, cell) = a.layout(r).unwrap();
            let mut p = Probe::new(r);
            a.draw(&mut p, r);
            assert!(!p.shapes.is_empty(), "{kind:?}");
            assert!(
                board.x >= r.x + 8 && board.x + board.w <= r.x + r.w - 8,
                "{kind:?}"
            );
            match kind {
                Kind::Chess | Kind::Checkers => {
                    let at = if kind == Kind::Chess { 52 } else { 40 };
                    let l = classic_games::layout(&a, r).unwrap();
                    let tile = l.square(at);
                    assert!(p.shapes.iter().any(|(s, _)| *s == tile));
                    assert!(a.pointer(r, tile.x + cell / 2, tile.y + cell / 2, 1, 1));
                    assert!(match &a.game {
                        Game::Chess(b) => b.selected == Some(at),
                        Game::Checkers(b) => b.selected == Some(at),
                        _ => false,
                    });
                }
                Kind::Solitaire => {
                    let l = classic_games::layout(&a, r).unwrap();
                    let card = l.card(6, 6);
                    assert!(p.shapes.iter().any(|(s, _)| *s == card));
                    assert!(a.pointer(r, card.x + card.w / 2, card.y + card.h / 2, 1, 1));
                    assert!(
                        matches!(&a.game,Game::Solitaire(b) if b.selected==Some(crate::solitaire::Place::Column(6,6)))
                    );
                }
                Kind::Defense => {
                    let (x, y) = defense::screen(board, cell, 3 * 256 + 128, 2 * 256 + 128);
                    assert_eq!(defense::hit(board, cell, x, y), Some(23));
                    assert!(p.shapes.iter().any(|(s, _)| s.contains(x, y)));
                    assert!(a.pointer(r, x, y, 1, 1));
                    assert!(matches!(&a.game,Game::Defense(b) if b.gold==60));
                }
                Kind::Breakout => {
                    assert!(p.shapes.iter().any(|(s, _)| *s == board));
                    assert!(a.pointer(r, board.x + board.w / 2, board.y + board.h / 2, 1, 1));
                    let mapped = (board.w / 2) * 480 / board.w - crate::breakout::PADDLE_WIDTH / 2;
                    assert!(matches!(&a.game,Game::Breakout(b) if !b.serving && b.paddle==mapped));
                }
                Kind::Sudoku | Kind::Prism => {
                    let cols = if kind == Kind::Sudoku { 9 } else { 8 };
                    let tile = rect(
                        board.x + (cols - 1) * cell,
                        board.y + (cols - 1) * cell,
                        cell - 1,
                        cell - 1,
                    );
                    assert!(p
                        .shapes
                        .iter()
                        .any(|(s, _)| s.contains(tile.x + 1, tile.y + 1)));
                    assert!(a.pointer(r, tile.x + cell / 2, tile.y + cell / 2, 1, 1));
                    assert_eq!(a.cursor, (cols * cols - 1) as usize);
                }
                Kind::Connect4 => {
                    assert!(a.pointer(r, board.x + 6 * cell + cell / 2, board.y + cell / 2, 1, 1));
                    assert!(matches!(&a.game,Game::Connect4(b) if b.board[41]==1));
                }
                Kind::Snake | Kind::Sokoban | Kind::Tiles => {
                    if let Game::Tiles(b) = &mut a.game {
                        b.cells = [0; 16];
                        b.cells[1] = 2;
                    }
                    if kind == Kind::Sokoban {
                        assert!(a.key(GameKey::Right, 1));
                    }
                    let part = if matches!(kind, Kind::Tiles | Kind::Sokoban) {
                        0
                    } else {
                        3
                    };
                    assert!(a.pointer(
                        r,
                        board.x + part * board.w / 4 + board.w / 8,
                        board.y + board.h + 12,
                        1,
                        1
                    ));
                    if kind == Kind::Tiles {
                        assert!(matches!(&a.game,Game::Tiles(b) if b.cells[0]==2));
                    }
                }
            }
            let mut p = Probe::new(r);
            a.draw(&mut p, r);
        }
        let mut mines = MinesWidget::new(1);
        let (board, cell) = MinesWidget::layout(r).unwrap();
        let mut p = Probe::new(r);
        mines.draw(&mut p, r);
        assert!(p
            .shapes
            .iter()
            .any(|(s, _)| s.contains(board.x + 8 * cell + 1, board.y + 8 * cell + 1)));
        assert!(mines.pointer(
            r,
            board.x + 8 * cell + cell / 2,
            board.y + 8 * cell + cell / 2,
            2,
            1
        ));
        assert_eq!(mines.cursor, 80);
        assert!(mines.game.flags[80]);
        mines.draw(&mut Probe::new(r), r);
        let mut tetris = TetrisWidget::new(1);
        let (board, cell) = TetrisWidget::layout(r).unwrap();
        let mut p = Probe::new(r);
        tetris.draw(&mut p, r);
        assert!(p
            .shapes
            .iter()
            .any(|(s, _)| *s == rect(board.x, board.y, cell - 1, cell - 1)));
        assert!(tetris.pointer(r, r.x + 110, r.y + 12, 1, 1));
        assert!(tetris.paused);
        tetris.draw(&mut Probe::new(r), r);
    }
}

#[test]
fn views_grow_past_old_caps_without_stretching_cells_or_mutating_retained_models() {
    let normal = rect(0, 0, 576, 476);
    let wide = rect(0, 0, 1180, 680);
    let compact = rect(0, 0, 320, 320);
    let mut saved = SavedGames::default();
    for kind in Kind::ALL {
        let mut a = Arcade::new(kind, 0);
        a.paused = false;
        if matches!(kind, Kind::Chess | Kind::Checkers) {
            a.key(GameKey::Notes, 1);
            a.cursor = if kind == Kind::Chess { 52 } else { 40 };
            a.key(GameKey::Reveal, 2);
            a.cursor = if kind == Kind::Chess { 36 } else { 33 };
            a.key(GameKey::Reveal, 3);
            a.tick(20);
        } else if kind == Kind::Solitaire {
            a.key(GameKey::Drop, 1);
        }
        let (n, _) = a.layout(normal).unwrap();
        let (b, _) = a.layout(wide).unwrap();
        assert!(
            b.w > n.w && b.h > n.h,
            "{kind:?} did not grow: {n:?} / {b:?}"
        );
        a.key(GameKey::Pause, 21);
        let mut expected = Probe::new(normal);
        a.draw(&mut expected, normal);
        a.draw(&mut Probe::new(compact), compact);
        a.draw(&mut Probe::new(wide), wide);
        saved.park(a);
        // Visiting a different game must not consume CPU work or change a deal.
        let _other = Arcade::new(Kind::Tiles, 77);
        let (mut restored, retained) = saved.restore(kind, 10000);
        assert!(retained);
        assert!(!restored.tick(20000));
        let mut actual = Probe::new(normal);
        restored.draw(&mut actual, normal);
        assert_eq!(expected.shapes, actual.shapes, "{kind:?}");
        assert_eq!(expected.labels, actual.labels, "{kind:?}");
        restored.key(GameKey::Pause, 20000);
        if matches!(kind, Kind::Chess | Kind::Checkers) {
            for n in 1..=31 {
                restored.tick(20000 + n * 16);
            }
            assert!(
                matches!(&restored.game,
                Game::Chess(b) if b.position.turn==1)
                    || matches!(&restored.game,Game::Checkers(b) if b.position.turn==1)
            );
        }
    }
    assert!(MinesWidget::layout(wide).unwrap().1 > MinesWidget::layout(normal).unwrap().1);
    assert!(TetrisWidget::layout(wide).unwrap().1 > TetrisWidget::layout(normal).unwrap().1);
}

#[test]
fn odd_menu_row_keyboard_and_pointer_scrolling_reach_every_game() {
    let r = rect(30, 40, 320, 180);
    let mut m = LowerMenu::new(true, 0);
    for choice in Choice::ALL {
        assert_eq!(m.selected, choice.index());
        m.draw(&mut Probe::new(r), r, None);
        let item = m.item(r, m.selected).unwrap();
        assert!(matches!(m.pointer(r,item.x+4,item.y+4,1),
            crate::arcade_menu::Action::Choose(c) if c==choice));
        m.key(GameKey::Right);
    }
    assert_eq!(m.selected, 0);
    m.key(GameKey::Up);
    assert_eq!(m.selected, 12);
    m.key(GameKey::Down);
    assert_eq!(m.selected, 0);
    m.key(GameKey::Right);
    m.key(GameKey::Up);
    assert_eq!(m.selected, 12);
    m.key(GameKey::Up);
    assert_eq!(m.selected, 10);
    // Header's pointer scroll keeps the selected item visible at compact height.
    for _ in 0..7 {
        let popup = LowerMenu::popup(r).unwrap();
        m.pointer(r, popup.x + popup.w - 24, popup.y + 12, 1);
        assert!(m.item(r, m.selected).is_some());
        m.draw(&mut Probe::new(r), r, None);
    }
}

#[test]
fn worst_case_solitaire_piles_keep_ranks_and_hit_slices_visible() {
    let mut a = Arcade::new(Kind::Solitaire, 1);
    if let Game::Solitaire(b) = &mut a.game {
        b.lengths[6] = 19;
        b.hidden[6] = 6;
        for row in 0..19 {
            b.columns[6][row] = (row % 52) as u8;
        }
    }
    for (w, h) in [(320, 360), (576, 476), (1180, 680)] {
        let r = rect(23, 39, w, h);
        let l = classic_games::layout(&a, r).unwrap();
        let mut p = Probe::new(r);
        a.draw(&mut p, r);
        if let Game::Solitaire(b) = &a.game {
            for row in 6..19 {
                let c = l.card(6, row);
                assert_eq!(l.hit(b, c.x + c.w / 2, c.y + 2), Some(7 + 6 * 19 + row));
                if row < 18 {
                    let next = l.card(6, row + 1).y;
                    assert!(next - c.y >= 8);
                    for t in p
                        .texts
                        .iter()
                        .filter(|t| t.x >= c.x && t.x < c.x + c.w && t.y >= c.y && t.y < next)
                    {
                        assert!(
                            t.y + t.h <= next,
                            "tableau rank cropped by next card: {t:?}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn prism_failed_swap_releases_selection_and_distant_gems_reselect_without_spending_moves() {
    for (w, h) in [(320, 320), (576, 476), (1180, 680)] {
        let r = rect(23, 39, w, h);
        let mut a = Arcade::new(Kind::Prism, 0);
        if let Game::Prism(b) = &mut a.game {
            b.cells = core::array::from_fn(|i| ((i % 8 + 2 * (i / 8)) % 6 + 1) as u8);
            b.cells[0] = 1;
            b.cells[1] = 2;
            b.cells[2] = 1;
            b.cells[9] = 1;
        }
        let before = match &a.game {
            Game::Prism(b) => b.cells,
            _ => unreachable!(),
        };
        let (board, cell) = a.layout(r).unwrap();
        let click = |a: &mut Arcade, at: usize| {
            assert!(a.pointer(
                r,
                board.x + (at % 8) as i32 * cell + cell / 2,
                board.y + (at / 8) as i32 * cell + cell / 2,
                1,
                1
            ));
        };
        click(&mut a, 30);
        assert_eq!(a.swap_from, Some(30));
        click(&mut a, 31);
        assert_eq!(a.swap_from, None);
        assert_eq!(a.notice, "No match - no move spent");
        click(&mut a, 63);
        assert_eq!(a.swap_from, Some(63));
        click(&mut a, 1);
        assert_eq!(a.swap_from, Some(1));
        click(&mut a, 1);
        assert_eq!(a.swap_from, None);
        for key in [GameKey::Reveal, GameKey::Drop] {
            assert!(a.key(key, 2));
            assert_eq!(a.swap_from, Some(1));
            assert!(a.key(GameKey::Erase, 3));
            assert_eq!(a.swap_from, None);
            assert!(a.key(key, 4));
            assert!(a.key(key, 5));
            assert_eq!(a.swap_from, None);
        }
        assert_eq!(a.notice, "Selection cleared");
        assert!(matches!(&a.game, Game::Prism(b)
            if b.cells == before && b.moves == 20 && b.score == 0
                && b.phase == crate::match3::Phase::Idle));
        let mut p = Probe::new(r);
        a.draw(&mut p, r);
        let tile = rect(board.x + cell, board.y, cell - 2, cell - 2);
        assert!(p.shapes.iter().any(|(s, c)| *s == tile && *c != 0xf9b75e));
        assert!(!p.shapes.iter().any(|(s, c)| *s == tile && *c == 0xf9b75e));
        assert!(p.labels.iter().any(|text| text == "Selection cleared"));
        click(&mut a, 1);
        click(&mut a, 9);
        assert_eq!(a.swap_from, None);
        assert!(matches!(&a.game, Game::Prism(b)
            if b.moves == 19 && b.phase == crate::match3::Phase::Clearing));
    }
}

#[test]
fn classics_pointer_modes_moves_promotions_restart_and_solitaire_sequences() {
    for (w, h) in [(576, 476), (1180, 680), (320, 360)] {
        let r = rect(23, 39, w, h);
        for kind in [Kind::Chess, Kind::Checkers] {
            let mut a = Arcade::new(kind, 0);
            assert!(a.pointer(r, r.x + 20, r.y + 44, 1, 1));
            let l = classic_games::layout(&a, r).unwrap();
            let (f, t) = if kind == Kind::Chess {
                (52, 36)
            } else {
                (40, 33)
            };
            for at in [f, t] {
                let tile = l.square(at);
                assert!(a.pointer(r, tile.x + tile.w / 2, tile.y + tile.h / 2, 1, 2));
            }
            assert!(
                matches!(&a.game,Game::Chess(b) if b.position.turn==-1)
                    || matches!(&a.game,Game::Checkers(b) if b.position.turn==-1)
            );
            for n in 1..=32 {
                a.tick(n * 16);
            }
            assert!(
                matches!(&a.game,Game::Chess(b) if b.position.turn==1)
                    || matches!(&a.game,Game::Checkers(b) if b.position.turn==1)
            );
            a.key(GameKey::Restart, 600);
            assert!(
                matches!(&a.game,Game::Chess(b) if b.mode==crate::board_games::Mode::Cpu)
                    || matches!(&a.game,Game::Checkers(b) if b.mode==crate::board_games::Mode::Cpu)
            );
            a.draw(&mut Probe::new(r), r);
        }
        let mut a = Arcade::new(Kind::Chess, 0);
        if let Game::Chess(b) = &mut a.game {
            b.position.cells = [0; 64];
            b.position.cells[60] = crate::chess::KING;
            b.position.cells[4] = -crate::chess::KING;
            b.position.cells[8] = crate::chess::PAWN;
            b.position.castling = 0;
        }
        let l = classic_games::layout(&a, r).unwrap();
        assert!(a.pointer(r, r.x + 8 + 3 * 52 + 12, l.board.y + l.board.h + 18, 1, 1));
        for at in [8, 0] {
            let tile = l.square(at);
            a.pointer(r, tile.x + tile.w / 2, tile.y + tile.h / 2, 1, 2);
        }
        assert!(matches!(&a.game,Game::Chess(b) if b.position.cells[0]==crate::chess::KNIGHT));
        let mut a = Arcade::new(Kind::Solitaire, 0);
        if let Game::Solitaire(b) = &mut a.game {
            b.lengths = [3, 1, 0, 0, 0, 0, 0];
            b.hidden = [1, 0, 0, 0, 0, 0, 0];
            b.columns[0][0] = 24;
            b.columns[0][1] = 20;
            b.columns[0][2] = 6;
            b.columns[1][0] = 8;
        }
        for (c, row) in [(0, 1), (1, 0)] {
            let l = classic_games::layout(&a, r).unwrap();
            let tile = l.card(c, row);
            assert!(a.pointer(r, tile.x + tile.w / 2, tile.y + 2, 1, 2));
        }
        assert!(matches!(&a.game,Game::Solitaire(b)
                                if b.hidden[0]==0 && b.lengths[0]==1 && b.lengths[1]==3
                                && b.columns[1][1]==20 && b.columns[1][2]==6));
        a.draw(&mut Probe::new(r), r);
        let before = if let Game::Solitaire(b) = &a.game {
            b.columns
        } else {
            unreachable!()
        };
        a.key(GameKey::Restart, 0);
        assert!(
            matches!(&a.game,Game::Solitaire(b) if b.columns!=before && b.moves==0 && b.stock_count()==24)
        );
    }
}
