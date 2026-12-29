//! Compile and exercise the real desktop Arcade dispatcher on HOST.
//! Only its page allocator/logging boundary is substituted; no Minik syscalls
//! are executed and this is not Native/runtime qualification.
extern crate self as minik_user;
pub use minik_apps::{
    graphical_games::{GameKey, MinesWidget, Painter, TetrisWidget},
    wm::Rect,
};
pub use std::{eprintln, println};
pub type Result<T> = core::result::Result<T, i64>;
pub const PAGE_SIZE: usize = 4096;
pub const VM_READ: u64 = 1;
pub const VM_WRITE: u64 = 2;
pub const NO_MEMORY: i64 = -12;
pub fn error_message(_: i64) -> &'static str {
    "host allocator error"
}
pub mod memory {
    use super::*;
    pub fn reserve(pages: usize, _flags: u64) -> Result<u64> {
        let layout = std::alloc::Layout::from_size_align(pages * PAGE_SIZE, PAGE_SIZE).unwrap();
        let p = unsafe { std::alloc::alloc(layout) };
        if p.is_null() {
            Err(NO_MEMORY)
        } else {
            Ok(p as u64)
        }
    }
    pub fn unmap(address: u64, pages: usize) -> Result<()> {
        let layout = std::alloc::Layout::from_size_align(pages * PAGE_SIZE, PAGE_SIZE).unwrap();
        unsafe {
            std::alloc::dealloc(address as *mut u8, layout);
        }
        Ok(())
    }
}
#[path = "../apps/src/bin/minikwm/arcade_client.rs"]
mod arcade_client;

use arcade_client::Games;
use minik_apps::{
    arcade::{Arcade, Kind, SavedGames},
    arcade_menu::{Choice, LowerMenu},
};

#[derive(Default, Debug, PartialEq)]
struct Picture {
    shapes: Vec<(Rect, u32)>,
    labels: Vec<(i32, i32, String, u32, u16)>,
}
impl Painter for Picture {
    fn fill(&mut self, r: Rect, c: u32) {
        self.shapes.push((r, c));
    }
    fn text(&mut self, x: i32, y: i32, s: &str, c: u32, size: u16) {
        self.labels.push((x, y, s.to_string(), c, size));
    }
}
fn choose(
    g: &mut Games,
    to: Choice,
    mines: &mut Option<MinesWidget>,
    tetris: &mut Option<TetrisWidget>,
    now: u64,
) {
    let from = Choice::ALL
        .iter()
        .position(|c| c.slug() == g.kind())
        .unwrap();
    assert!(g.key(GameKey::Menu, now, mines, tetris));
    for _ in 0..(to.index() + Choice::ALL.len() - from) % Choice::ALL.len() {
        assert!(g.key(GameKey::Right, now, mines, tetris));
    }
    assert!(g.key(GameKey::Reveal, now, mines, tetris));
    assert_eq!(g.kind(), to.slug());
}
fn picture(
    g: &Games,
    r: Rect,
    mines: &Option<MinesWidget>,
    tetris: &Option<TetrisWidget>,
) -> Picture {
    let mut p = Picture::default();
    g.draw(&mut p, r, mines.as_ref(), tetris.as_ref());
    p
}

#[test]
fn desktop_dispatch_retains_all_thirteen_games_and_pauses_menu_focus_and_cpu() {
    let r = Rect {
        x: 32,
        y: 48,
        w: 576,
        h: 520,
    };
    let (mut mines, mut tetris) = (None, None);
    let mut g = Games::new(Some(Kind::Tiles), 0).unwrap();
    for to in Choice::ALL {
        choose(&mut g, to, &mut mines, &mut tetris, 10);
        assert!(g.key(GameKey::Restart, 11, &mut mines, &mut tetris));
        assert_eq!(g.is_mines(), to == Choice::Mines);
        assert_eq!(g.is_tetris(), to == Choice::Tetris);
        if matches!(to, Choice::Native(Kind::Chess | Kind::Checkers)) {
            g.key(GameKey::Notes, 11, &mut mines, &mut tetris);
            let a = Arcade::new(
                if to == Choice::Native(Kind::Chess) {
                    Kind::Chess
                } else {
                    Kind::Checkers
                },
                0,
            );
            let (board, cell) = a.layout(LowerMenu::game_rect(r)).unwrap();
            let (from, dest) = if to == Choice::Native(Kind::Chess) {
                (52, 36)
            } else {
                (40, 33)
            };
            for at in [from, dest] {
                assert!(g.pointer(
                    r,
                    board.x + (at % 8) * cell + cell / 2,
                    board.y + (at / 8) * cell + cell / 2,
                    1,
                    12,
                    &mut mines,
                    &mut tetris
                ));
            }
            assert!(!g.tick(32)); // One bounded CPU batch, not a whole search.
        } else if to == Choice::Native(Kind::Solitaire) {
            assert!(g.key(GameKey::Drop, 12, &mut mines, &mut tetris));
        } else if to == Choice::Mines {
            assert!(g.key(GameKey::Flag, 12, &mut mines, &mut tetris));
        } else if to == Choice::Tetris {
            assert!(g.key(GameKey::Drop, 12, &mut mines, &mut tetris));
        }
        g.suspend(33);
        // Mines/Tetris are also paused by the outer WM loop; exercise their
        // existing dispatch path instead of pretending Games owns their timers.
        if to == Choice::Mines {
            g.key(GameKey::Pause, 33, &mut mines, &mut tetris);
        }
        if to == Choice::Tetris {
            g.key(GameKey::Pause, 33, &mut mines, &mut tetris);
        }
        let before = picture(&g, r, &mines, &tetris);
        g.tick(9000);
        assert_eq!(picture(&g, r, &mines, &tetris), before);
        let other = if to == Choice::Native(Kind::Tiles) {
            Choice::Native(Kind::Chess)
        } else {
            Choice::Native(Kind::Tiles)
        };
        choose(&mut g, other, &mut mines, &mut tetris, 9010);
        choose(&mut g, to, &mut mines, &mut tetris, 9020);
        assert_eq!(picture(&g, r, &mines, &tetris), before, "{}", to.slug());
        g.draw(
            &mut Picture::default(),
            Rect {
                x: 20,
                y: 30,
                w: 1180,
                h: 724,
            },
            mines.as_ref(),
            tetris.as_ref(),
        );
        g.draw(
            &mut Picture::default(),
            Rect {
                x: 20,
                y: 30,
                w: 320,
                h: 404,
            },
            mines.as_ref(),
            tetris.as_ref(),
        );
        assert_eq!(picture(&g, r, &mines, &tetris), before);
        g.trace(mines.as_ref(), tetris.as_ref());
    }
}

#[test]
fn actual_lower_menu_blocks_board_input_and_cpu_until_explicit_resume() {
    let r = Rect {
        x: 32,
        y: 48,
        w: 576,
        h: 520,
    };
    let (mut mines, mut tetris) = (None, None);
    let mut g = Games::new(Some(Kind::Chess), 0).unwrap();
    g.key(GameKey::Notes, 1, &mut mines, &mut tetris);
    let a = Arcade::new(Kind::Chess, 0);
    let (b, c) = a.layout(LowerMenu::game_rect(r)).unwrap();
    for at in [52, 36] {
        g.pointer(
            r,
            b.x + (at % 8) * c + c / 2,
            b.y + (at / 8) * c + c / 2,
            1,
            2,
            &mut mines,
            &mut tetris,
        );
    }
    g.key(GameKey::Menu, 3, &mut mines, &mut tetris);
    let before = picture(&g, r, &mines, &tetris);
    for n in 1..100 {
        assert!(!g.tick(n * 16));
    }
    assert_eq!(before, picture(&g, r, &mines, &tetris));
    g.key(GameKey::Menu, 2000, &mut mines, &mut tetris);
    let paused = picture(&g, r, &mines, &tetris);
    assert!(paused.labels.iter().any(|(_, _, s, _, _)| s == "PAUSED"));
    for n in 1..100 {
        assert!(!g.tick(2000 + n * 16));
    }
    assert_eq!(paused, picture(&g, r, &mines, &tetris));
    g.key(GameKey::Pause, 4000, &mut mines, &mut tetris);
    for n in 1..=32 {
        g.tick(4000 + n * 16);
    }
    let done = picture(&g, r, &mines, &tetris);
    assert!(done
        .labels
        .iter()
        .any(|(_, _, s, _, _)| s == "WHITE TO MOVE"));
}

#[test]
fn initial_compact_desktop_menu_scrolls_to_and_launches_solitaire_by_pointer() {
    let r = Rect {
        x: 32,
        y: 48,
        w: 240,
        h: 126,
    };
    let (mut mines, mut tetris) = (None, None);
    let mut g = Games::new(None, 0).unwrap();
    let before = picture(&g, r, &mines, &tetris);
    for (x, y, text, _, size) in &before.labels {
        assert!(
            *x >= r.x && *x + text.len() as i32 * minik_apps::ui::text_advance(*size) <= r.x + r.w
        );
        assert!(*y >= r.y && *y + i32::from(*size) <= r.y + r.h);
    }
    let popup = LowerMenu::popup(r).unwrap();
    for _ in 0..6 {
        assert!(g.pointer(
            r,
            popup.x + popup.w - 24,
            popup.y + 12,
            1,
            1,
            &mut mines,
            &mut tetris
        ));
    }
    let menu = LowerMenu::new(true, 12);
    let item = menu.item(r, 12).unwrap();
    assert!(g.pointer(r, item.x + 10, item.y + 10, 1, 2, &mut mines, &mut tetris));
    assert_eq!(g.kind(), "solitaire");
}

#[test]
#[ignore = "writes real HOST Painter previews only when MINIK_CHESS_HOST_OUTPUT is explicit"]
fn render_graphical_chess_host_previews() {
    use std::io::Write;
    struct Pixels {
        w: i32,
        h: i32,
        pixels: Vec<u32>,
    }
    impl Painter for Pixels {
        fn fill(&mut self, r: Rect, color: u32) {
            for y in r.y.max(0)..(r.y + r.h).min(self.h) {
                for x in r.x.max(0)..(r.x + r.w).min(self.w) {
                    self.pixels[(y * self.w + x) as usize] = color;
                }
            }
        }
        fn text(&mut self, x: i32, y: i32, text: &str, color: u32, size: u16) {
            let width = minik_apps::ui::text_advance(size);
            let height = minik_apps::ui::text_height(size);
            for (i, ch) in text.chars().enumerate() {
                for cy in 0..height {
                    for cx in 0..width {
                        let (px, py) = (x + i as i32 * width + cx, y + cy);
                        if px < 0 || px >= self.w || py < 0 || py >= self.h {
                            continue;
                        }
                        let alpha = minik_apps::ui::character_coverage(
                            ch,
                            size,
                            1,
                            &[],
                            cx as usize,
                            cy as usize,
                        );
                        let at = (py * self.w + px) as usize;
                        self.pixels[at] = minik_apps::ui::blend(self.pixels[at], color, alpha);
                    }
                }
            }
        }
    }
    let out = std::env::var_os("MINIK_CHESS_HOST_OUTPUT").expect("explicit HOST output directory");
    let out = std::path::Path::new(&out);
    std::fs::create_dir_all(out).unwrap();
    for (name, w, h) in [
        ("compact", 320, 364),
        ("normal", 576, 520),
        ("maximized", 1180, 724),
    ] {
        let r = Rect { x: 0, y: 0, w, h };
        let mut game = Games::new(Some(Kind::Chess), 0).unwrap();
        let (mut mines, mut tetris) = (None, None);
        game.key(GameKey::Notes, 1, &mut mines, &mut tetris);
        let a = Arcade::new(Kind::Chess, 0);
        let (board, cell) = a.layout(LowerMenu::game_rect(r)).unwrap();
        game.pointer(
            r,
            board.x + 4 * cell + cell / 2,
            board.y + 6 * cell + cell / 2,
            1,
            2,
            &mut mines,
            &mut tetris,
        );
        let mut p = Pixels {
            w,
            h,
            pixels: vec![0; (w * h) as usize],
        };
        game.draw(&mut p, r, None, None);
        let path = out.join(format!("host-chess-{name}.ppm"));
        let mut f = std::io::BufWriter::new(std::fs::File::create(&path).unwrap());
        write!(f, "P6\n{w} {h}\n255\n").unwrap();
        for pixel in p.pixels {
            f.write_all(&[(pixel >> 16) as u8, (pixel >> 8) as u8, pixel as u8])
                .unwrap();
        }
        f.flush().unwrap();
        println!(
            "HOST real Arcade/Painter render (not Native): {}",
            path.display()
        );
    }
}

#[test]
fn fixed_models_do_not_expand_content_or_retention_into_large_histories() {
    let arcade = core::mem::size_of::<Arcade>();
    let saved = core::mem::size_of::<SavedGames>();
    println!(
        "HOST sizes: Arcade={arcade}, SavedGames={saved}, Games={}",
        core::mem::size_of::<Games>()
    );
    assert!(arcade < 24 * 1024);
    assert!(saved < 48 * 1024);
    assert!(core::mem::size_of::<Games>() < 24 * 1024);
    assert!(saved.div_ceil(PAGE_SIZE) * PAGE_SIZE < 1024 * 1024);
}
