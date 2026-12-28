use super::{App, Rect, Row};
use core::fmt::Write;
use minik_apps::desktop::Text;
use minik_apps::ui;
use minik_user as os;

pub const APPS: [App; 8] = [
    App::Files,
    App::Settings,
    App::Browser,
    App::Video,
    App::Mines,
    App::Tetris,
    App::Mail,
    App::Terminal,
];
pub const DOCK: [Option<App>; 9] = [
    None,
    Some(App::Files),
    Some(App::Browser),
    Some(App::Video),
    Some(App::Settings),
    Some(App::Mines),
    Some(App::Tetris),
    Some(App::Mail),
    Some(App::Terminal),
];
pub struct Launcher {
    pub open: bool,
    pub selected: usize,
    status: Text<192>,
    width: i32,
    height: i32,
}
impl Launcher {
    pub fn new(open: bool, width: i32, height: i32) -> Self {
        Self {
            open,
            selected: 0,
            status: Text::default(),
            width,
            height,
        }
    }
    pub fn key(&mut self, code: u64, bytes: &[u8]) -> Option<App> {
        if code & 128 != 0 {
            return None;
        }
        if code == 59 {
            self.open = !self.open;
        } else if self.open {
            match code {
                0x148 | 0x150 => self.selected = (self.selected + 4) % APPS.len(),
                0x14b => self.selected = (self.selected + APPS.len() - 1) % APPS.len(),
                0x14d => self.selected = (self.selected + 1) % APPS.len(),
                0x147 => self.selected = 0,
                _ => match bytes {
                    [27] => self.open = false,
                    [13] => {
                        self.open = false;
                        return Some(APPS[self.selected]);
                    }
                    _ => {}
                },
            }
        }
        None
    }
    pub fn menu(x: i32, y: i32) -> bool {
        Rect {
            x: 80,
            y: 0,
            w: 116,
            h: 40,
        }
        .contains(x, y)
    }
    pub fn click(&mut self, x: i32, y: i32) -> Option<App> {
        if Self::menu(x, y) {
            self.open = !self.open;
            return None;
        }
        if self.open {
            for (index, app) in APPS.iter().enumerate() {
                if self.item(index).contains(x, y) {
                    self.selected = index;
                    self.open = false;
                    return Some(*app);
                }
            }
            self.open = false;
        }
        None
    }
    pub fn item(&self, index: usize) -> Rect {
        let bounds = self.bounds();
        let step = (bounds.w - 36) / 4;
        Rect {
            x: bounds.x + 18 + (index as i32 % 4) * step,
            y: bounds.y + 52 + (index as i32 / 4) * 118,
            w: step - 12,
            h: 102,
        }
    }
    pub fn bounds(&self) -> Rect {
        let width = 648.min(self.width - 24);
        Rect {
            x: (self.width - width) / 2,
            y: (self.height - 340) / 2,
            w: width,
            h: 340,
        }
    }
    pub fn error(&mut self, app: App, error: i64) {
        self.open = true;
        self.status.set("").expect("empty");
        let _=write!(self.status,"{}: {} ({}). Use --desktop-profile for multiple bounded apps; check source/configuration.",
            app.title(),os::error_message(error),error);
        os::eprintln!(
            "applications: {}: {} ({})",
            app.title(),
            os::error_message(error),
            error
        );
    }
    pub fn clear(&mut self) {
        self.status.set("").expect("empty");
    }
    pub fn draw(&self, row: &mut Row<'_>) {
        if !self.open {
            return;
        }
        let bounds = self.bounds();
        row.rounded(
            Rect {
                x: bounds.x + 4,
                y: bounds.y + 6,
                ..bounds
            },
            16,
            0,
            90,
        );
        row.rounded(bounds, 14, 0x252733, 255);
        row.text(bounds.x + 24, bounds.y + 12, "Applications", 0xf1f1f5);
        for (index, app) in APPS.iter().enumerate() {
            let r = self.item(index);
            if index == self.selected {
                row.rounded(r, 7, 0x3c5260, 255);
            }
            let icon = Rect {
                x: r.x + (r.w - 44) / 2,
                y: r.y + 8,
                w: 44,
                h: 44,
            };
            row.rounded(icon, 7, 0x394150, 255);
            icon_draw(row, *app, icon);
            let width: i32 = app.title().bytes().map(ui::ui_advance).sum();
            row.text(r.x + (r.w - width) / 2, r.y + 64, app.title(), 0xf1f1f5);
        }
        let message = if self.status.as_str().is_empty() {
            "Arrow keys + Enter open | Esc dismiss | F1 applications"
        } else {
            self.status.as_str()
        };
        for (index, line) in message.as_bytes().chunks(72).take(3).enumerate() {
            row.sized_text(
                bounds.x + 18,
                bounds.y + 296 + index as i32 * 14,
                core::str::from_utf8(line).expect("ASCII"),
                0xb5bdcf,
                12,
            );
        }
    }
}
pub fn dock(width: i32, height: i32) -> Rect {
    let w = dock_step(width) * DOCK.len() as i32 + 24;
    Rect {
        x: (width - w) / 2,
        y: height - 116,
        w,
        h: 84,
    }
}
fn dock_step(width: i32) -> i32 {
    76.min((width - 24) / DOCK.len() as i32)
}
pub fn dock_item(width: i32, height: i32, index: usize) -> Rect {
    let dock = dock(width, height);
    Rect {
        x: dock.x + 12 + index as i32 * dock_step(width),
        y: dock.y + 8,
        w: dock_step(width) - 12,
        h: 68,
    }
}
pub fn icon_draw(row: &mut Row<'_>, app: App, icon: Rect) {
    let x = icon.x + (icon.w - 30) / 2;
    let y = icon.y + (icon.h - 30) / 2;
    match app {
        App::Files => {
            row.rect(
                Rect {
                    x: x + 6,
                    y: y + 11,
                    w: 21,
                    h: 13,
                },
                0xe6bb5c,
            );
            row.rect(
                Rect {
                    x: x + 6,
                    y: y + 7,
                    w: 10,
                    h: 5,
                },
                0xf2d07c,
            );
        }
        App::Video => {
            for n in 0i32..16 {
                row.rect(
                    Rect {
                        x: x + 11,
                        y: y + 7 + n,
                        w: (8 - (n - 8).abs()).max(0),
                        h: 1,
                    },
                    0xe5e6ef,
                );
            }
        }
        App::Mines => {
            for dy in 0..2 {
                for dx in 0..2 {
                    row.rect(
                        Rect {
                            x: x + 7 + dx * 9,
                            y: y + 7 + dy * 9,
                            w: 7,
                            h: 7,
                        },
                        0x66d6c2,
                    );
                }
            }
        }
        App::Tetris => {
            for (dx, dy) in [(0, 0), (1, 0), (1, 1), (2, 1)] {
                row.rect(
                    Rect {
                        x: x + 5 + dx * 7,
                        y: y + 8 + dy * 7,
                        w: 6,
                        h: 6,
                    },
                    0x66d6c2,
                );
            }
        }
        App::Browser => {
            row.circle(x + 15, y + 15, 13, 0x97d6eb);
            row.circle(x + 15, y + 15, 10, 0x394150);
            row.rect(
                Rect {
                    x: x + 3,
                    y: y + 14,
                    w: 24,
                    h: 2,
                },
                0x97d6eb,
            );
            row.rect(
                Rect {
                    x: x + 14,
                    y: y + 3,
                    w: 2,
                    h: 24,
                },
                0x97d6eb,
            );
        }
        App::Settings => {
            row.circle(x + 15, y + 15, 10, 0xc8baff);
            row.circle(x + 15, y + 15, 5, 0x394150);
            for (dx, dy) in [(-2, -14), (-2, 9), (-14, -2), (9, -2)] {
                row.rect(
                    Rect {
                        x: x + 15 + dx,
                        y: y + 15 + dy,
                        w: 5,
                        h: 5,
                    },
                    0xc8baff,
                );
            }
        }
        App::Mail => {
            row.rounded(
                Rect {
                    x: x + 2,
                    y: y + 6,
                    w: 26,
                    h: 18,
                },
                3,
                0x9acaf7,
                255,
            );
            for n in 0..10 {
                row.rect(
                    Rect {
                        x: x + 5 + n,
                        y: y + 8 + n / 2,
                        w: 20 - n * 2,
                        h: 1,
                    },
                    0x394150,
                );
            }
        }
        _ => row.text(
            x + 7,
            y + 5,
            match app {
                App::Terminal => ">_",
                _ => "?",
            },
            0xe5e6ef,
        ),
    }
}
pub fn grid_icon(row: &mut Row<'_>, icon: Rect) {
    for y in 0..3 {
        for x in 0..3 {
            row.rounded(
                Rect {
                    x: icon.x + 9 + x * 10,
                    y: icon.y + 9 + y * 10,
                    w: 6,
                    h: 6,
                },
                2,
                0xc8baff,
                255,
            );
        }
    }
}
