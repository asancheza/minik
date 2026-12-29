use super::{App, Rect, Row};
use core::fmt::Write;
use minik_apps::desktop::Text;
use minik_apps::ui;
use minik_user as os;

pub use minik_apps::wm::APPS;
#[derive(Clone, Copy, PartialEq)]
pub enum DockItem {
    Applications,
    App(App),
    Trash,
}
impl DockItem {
    pub fn app(self) -> Option<App> {
        if let Self::App(app) = self {
            Some(app)
        } else {
            None
        }
    }
}
pub const DOCK: [DockItem; 12] = [
    DockItem::Applications,
    DockItem::App(App::Files),
    DockItem::App(App::Browser),
    DockItem::App(App::Video),
    DockItem::App(App::Settings),
    DockItem::App(App::Mines),
    DockItem::App(App::Tetris),
    DockItem::App(App::Mail),
    DockItem::App(App::Terminal),
    DockItem::App(App::Music),
    DockItem::App(App::Arcade),
    DockItem::Trash,
];
pub struct Launcher {
    pub open: bool,
    pub selected: usize,
    status: Text<192>,
    width: i32,
    height: i32,
}
impl Launcher {
    fn columns(&self) -> usize {
        if APPS.len() > 16 {
            5
        } else {
            4
        }
    }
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
                0x148 | 0x150 => {
                    let columns = self.columns();
                    let rows = APPS.len().div_ceil(columns);
                    let row = self.selected / columns;
                    let next = if code == 0x148 {
                        (row + rows - 1) % rows
                    } else {
                        (row + 1) % rows
                    };
                    self.selected = (next * columns + self.selected % columns).min(APPS.len() - 1);
                }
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
    pub fn click(&mut self, x: i32, y: i32) -> Option<App> {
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
        let columns = self.columns() as i32;
        let step = (bounds.w - 36) / columns;
        Rect {
            x: bounds.x + 18 + (index as i32 % columns) * step,
            y: bounds.y + 52 + (index as i32 / columns) * 118,
            w: step - 12,
            h: 102,
        }
    }
    pub fn bounds(&self) -> Rect {
        let width = 648.min(self.width - 24);
        let height = 104 + APPS.len().div_ceil(self.columns()) as i32 * 118;
        Rect {
            x: (self.width - width) / 2,
            y: (self.height - height) / 2,
            w: width,
            h: height,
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
    pub fn draw(&self, row: &mut Row<'_>, accent: u32) {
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
        row.rounded(bounds, 18, 0x8793ae, 150);
        row.rounded(
            Rect {
                x: bounds.x + 1,
                y: bounds.y + 1,
                w: bounds.w - 2,
                h: bounds.h - 2,
            },
            17,
            0x18232d,
            255,
        );
        row.text(bounds.x + 24, bounds.y + 12, "Applications", 0xf1f1f5);
        for (index, app) in APPS.iter().enumerate() {
            let r = self.item(index);
            if index == self.selected {
                row.icon_round(r, 12, accent, 255);
                row.rounded(
                    Rect {
                        x: r.x + 10,
                        y: r.y + r.h - 5,
                        w: r.w - 20,
                        h: 2,
                    },
                    1,
                    0x98c9ff,
                    255,
                );
            }
            let icon = Rect {
                x: r.x + (r.w - 52) / 2,
                y: r.y + 6,
                w: 52,
                h: 52,
            };
            icon_plate(row, Some(*app), icon);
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
                bounds.y + bounds.h - 44 + index as i32 * 14,
                core::str::from_utf8(line).expect("ASCII"),
                0xb5bdcf,
                12,
            );
        }
    }
}

/// Original ribbon artwork: constant work per scanline, no full-frame buffer or blur.
pub fn backdrop(row: &mut Row<'_>, width: i32, height: i32, style: u8) {
    let t = row.physical_y * 1000 / (height * row.scale).max(1);
    let (wash_top, wash_bottom, rose_top, rose_bottom, blue_top, blue_bottom) = match style {
        1 => (0x302349, 0x191629, 0xeb936f, 0xa64266, 0x6a6f9c, 0x344277),
        2 => (0x1d2634, 0x121822, 0x4a5069, 0x29293e, 0x3c626e, 0x203646),
        _ => (0x071f3a, 0x18182b, 0xd38276, 0x703756, 0x3d9cac, 0x1d4e7e),
    };
    let wash = ui::blend(wash_top, wash_bottom, (t * 255 / 1000).min(255) as u8);
    row.rect(
        Rect {
            x: 0,
            y: row.y,
            w: width,
            h: 1,
        },
        wash,
    );
    let curve = (t - 200) * (t - 200) / 1000;
    let physical_width = width * row.scale;
    let right = physical_width * (680 + curve) / 1000;
    let rose = ui::blend(rose_top, rose_bottom, (t * 255 / 1000).min(255) as u8);
    row.physical_fill(right, physical_width, rose);
    let feather = 16 * row.scale;
    for x in (right - feather).max(0)..right.min(physical_width) {
        row.physical_alpha(x, rose, ((x - right + feather) * 255 / feather) as u8);
    }
    let bend = (t - 880) * (t - 880) / 1100;
    let ridge = physical_width * (600 - bend) / 1000;
    let blue = ui::blend(blue_top, blue_bottom, (t * 255 / 1000).min(255) as u8);
    row.physical_fill(0, ridge, blue);
    for x in ridge.max(0)..(ridge + feather).min(physical_width) {
        row.physical_alpha(x, blue, ((ridge + feather - x) * 255 / feather) as u8);
    }
}

pub fn workspace_button(width: i32, height: i32, index: i32) -> Rect {
    Rect {
        x: if width >= 920 {
            640
        } else {
            (width - 136).max(0)
        } + index * 32,
        y: if width >= 920 { 5 } else { height - 27 },
        w: 28,
        h: 22,
    }
}

pub fn hovered(width: i32, height: i32, x: i32, y: i32) -> Option<usize> {
    (0..DOCK.len()).find(|index| dock_item(width, height, *index).contains(x, y))
}

pub fn dock_damage(width: i32, height: i32, index: usize) -> Rect {
    let r = dock_item(width, height, index);
    Rect {
        x: r.x - 48,
        y: r.y - 44,
        w: r.w + 96,
        h: r.h + 52,
    }
}

pub fn icon_plate(row: &mut Row<'_>, app: Option<App>, r: Rect) {
    if row.y < r.y || row.y >= r.y + r.h + 3 {
        return;
    }
    row.icon_round(
        Rect {
            x: r.x + 1,
            y: r.y + 3,
            ..r
        },
        12,
        0,
        38,
    );
    let (top, bottom) = match app {
        Some(App::Files) => (0x4bd9ff, 0x007fe3),
        Some(App::Browser) => (0xfcfeff, 0xdceaf7),
        Some(App::Video) => (0xd65aef, 0x7639d5),
        Some(App::Music) => (0xeb7696, 0x8060be),
        Some(App::Notes) => (0xffd55e, 0xe9ab27),
        Some(App::Whiteboard) => (0x78bfc9, 0x357d91),
        Some(App::VoiceMemos) => (0x454549, 0x18181b),
        Some(App::Weather) => (0x6bbfd4, 0x284766),
        Some(App::PhotoBooth) => (0x647594, 0x28354b),
        Some(App::Calendar) => (0xf5b96c, 0xd86f54),
        Some(App::Activity) => (0x7ebfba, 0x397b96),
        Some(App::Photos) => (0x7ebfdb, 0x3b588a),
        Some(App::Store) => (0x639cef, 0x294a9c),
        Some(App::Settings) => (0xc3cedc, 0x75899f),
        Some(App::Mines) => (0x77e997, 0x13ad71),
        Some(App::Tetris) => (0xffbf64, 0xf76a4d),
        Some(App::Mail) => (0x58bfff, 0x0877eb),
        Some(App::Terminal) => (0x373b40, 0x101216),
        Some(App::Arcade) => (0x80e4cf, 0x239c94),
        Some(App::Calculator) => (0xeba557, 0xbf6c25),
        Some(App::Office) => (0xffa773, 0xd94e36),
        Some(App::Messages) => (0x6ddfa3, 0x228d72),
        Some(App::TextEditor) => (0xb9c7e9, 0x6c80b0),
        Some(App::DiskUtility) => (0xb9c9d8, 0x5b7188),
        Some(App::AppMonitor) => (0x99a6da, 0x56669d),
        Some(App::Preview) => (0x9fcdec, 0x587ca3),
        None | Some(App::Welcome) => (0xfcfdff, 0xe1e8f2),
    };
    let t = ((row.physical_y - r.y * row.scale) * 255 / (r.h * row.scale)).clamp(0, 255) as u8;
    row.icon_round(
        r,
        12,
        ui::blend(ui::blend(top, 0xffffff, 55), ui::blend(bottom, 0, 42), t),
        255,
    );
    let inner = Rect {
        x: r.x + 1,
        y: r.y + 1,
        w: r.w - 2,
        h: r.h - 2,
    };
    let surface = ui::blend(top, bottom, t);
    row.icon_round(
        inner,
        11,
        ui::blend(
            surface,
            0xffffff,
            ((255 - u32::from(t)).pow(2) * 24 / 65025) as u8,
        ),
        255,
    );
}

pub fn dock(width: i32, height: i32) -> Rect {
    let w = dock_step(width) * DOCK.len() as i32 + 24;
    Rect {
        x: (width - w) / 2,
        y: height - 116,
        w,
        h: 76,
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
        App::PhotoBooth => {
            row.icon_round(Rect { x, y: y + 6, w: 30, h: 22 }, 4, 0xe0e8f4, 255);
            row.icon_round(Rect { x: x + 8, y: y + 9, w: 16, h: 16 }, 7, 0x233d61, 255);
            row.icon_round(Rect { x: x + 12, y: y + 13, w: 8, h: 8 }, 4, 0x70c9d4, 255);
            row.rect(Rect { x: x + 4, y: y + 3, w: 10, h: 4 }, 0xe0e8f4);
        }
        App::VoiceMemos => {
            for (i, h) in [8, 14, 24, 16, 30, 20, 10].into_iter().enumerate() {
                row.rect(Rect { x: x + i as i32 * 4 + 1, y: y + 15 - h / 2, w: 2, h }, 0xff4048);
            }
        }
        App::Calculator => {
            row.icon_round(Rect { x: x + 4, y: y + 1, w: 22, h: 29 }, 3, 0x353740, 255);
            row.rect(Rect { x: x + 7, y: y + 5, w: 16, h: 6 }, 0xdce5df);
            for index in 0..9 {
                row.rect(Rect {
                    x: x + 7 + index % 3 * 6,
                    y: y + 14 + index / 3 * 5,
                    w: 4,
                    h: 3,
                }, if index % 3 == 2 { 0xf3ab55 } else { 0xf1f1f5 });
            }
        }
        App::Office => {
            for (dx, dy, color) in [(0, 0, 0x619fee), (9, 4, 0x59bb91), (3, 12, 0xffcf68)] {
                row.icon_round(Rect { x: x + dx, y: y + dy, w: 18, h: 18 }, 3, color, 255);
                for line in 0..3 {
                    row.rect(Rect {
                        x: x + dx + 4,
                        y: y + dy + 5 + line * 3,
                        w: 10,
                        h: 1,
                    }, 0xfbfdff);
                }
            }
        }
        App::Messages => {
            row.icon_round(Rect { x: x + 1, y: y + 3, w: 28, h: 20 }, 6, 0xf5fffb, 255);
            for dy in 0..6 {
                row.rect(Rect { x: x + 6, y: y + 21 + dy, w: 6 - dy, h: 1 }, 0xf5fffb);
            }
            for dx in [7, 14, 21] {
                row.icon_round(Rect { x: x + dx, y: y + 12, w: 3, h: 3 }, 1, 0x237966, 255);
            }
        }
        App::TextEditor => {
            row.icon_round(Rect { x: x + 3, y: y + 1, w: 23, h: 28 }, 3, 0xfbfdff, 255);
            for dy in [7, 12, 17] {
                row.rect(Rect { x: x + 7, y: y + dy, w: 14, h: 1 }, 0x6c80b0);
            }
            for dx in 0..3 {
                row.line((x + 15 + dx, y + 27), (x + 26 + dx, y + 10), 0xffcd6b);
            }
            row.line((x + 14, y + 28), (x + 16, y + 25), 0x394b65);
        }
        App::DiskUtility => {
            row.icon_round(Rect { x: x + 2, y: y + 2, w: 26, h: 26 }, 4, 0xe5eaf2, 255);
            row.icon_round(Rect { x: x + 7, y: y + 6, w: 16, h: 16 }, 8, 0x7d91a9, 255);
            row.icon_round(Rect { x: x + 13, y: y + 12, w: 4, h: 4 }, 2, 0xeaf0f6, 255);
            row.rect(Rect { x: x + 5, y: y + 24, w: 15, h: 1 }, 0x5b7188);
            row.rect(Rect { x: x + 22, y: y + 24, w: 3, h: 1 }, 0x2dbe88);
        }
        App::AppMonitor => {
            row.icon_round(Rect { x: x + 1, y: y + 3, w: 28, h: 20 }, 3, 0x172b3b, 255);
            for (start, end) in [
                ((3, 15), (8, 15)), ((8, 15), (11, 8)), ((11, 8), (15, 19)),
                ((15, 19), (19, 12)), ((19, 12), (26, 12)),
            ] {
                row.line((x + start.0, y + start.1), (x + end.0, y + end.1), 0x76e9be);
            }
            row.rect(Rect { x: x + 13, y: y + 23, w: 4, h: 4 }, 0xe9efff);
            row.rect(Rect { x: x + 7, y: y + 27, w: 16, h: 2 }, 0xe9efff);
        }
        App::Preview => {
            row.icon_round(Rect { x: x + 5, y: y + 1, w: 24, h: 23 }, 2, 0xc3d7e8, 255);
            row.icon_round(Rect { x: x + 1, y: y + 4, w: 25, h: 23 }, 2, 0xfbfdff, 255);
            row.rect(Rect { x: x + 3, y: y + 6, w: 21, h: 17 }, 0x9acde5);
            for line in 0..10 {
                row.rect(Rect { x: x + 4 + line / 2, y: y + 21 - line, w: 17 - line, h: 1 }, 0x467c79);
            }
            row.icon_round(Rect { x: x + 17, y: y + 14, w: 10, h: 10 }, 5, 0xfbfdff, 255);
            row.icon_round(Rect { x: x + 19, y: y + 16, w: 6, h: 6 }, 3, 0x5c82a6, 255);
            row.line((x + 24, y + 22), (x + 29, y + 28), 0xfbfdff);
            row.line((x + 23, y + 23), (x + 28, y + 29), 0xfbfdff);
        }
        App::Calendar => {
            row.icon_round(
                Rect {
                    x: x + 2,
                    y: y + 3,
                    w: 27,
                    h: 25,
                },
                4,
                0xfffaf2,
                255,
            );
            row.rect(
                Rect {
                    x: x + 2,
                    y: y + 6,
                    w: 27,
                    h: 6,
                },
                0xd26048,
            );
            for line in 0..2 {
                for col in 0..3 {
                    row.rect(
                        Rect {
                            x: x + 7 + col * 6,
                            y: y + 16 + line * 5,
                            w: 3,
                            h: 2,
                        },
                        0x8d6154,
                    );
                }
            }
        }
        App::Activity => {
            row.icon_round(
                Rect {
                    x: x + 1,
                    y: y + 2,
                    w: 28,
                    h: 27,
                },
                4,
                0x183942,
                255,
            );
            for (col, height) in [9, 17, 12, 21].iter().enumerate() {
                row.rect(
                    Rect {
                        x: x + 5 + col as i32 * 5,
                        y: y + 25 - height,
                        w: 3,
                        h: *height,
                    },
                    0x98e4d4,
                );
            }
        }
        App::Files => {
            row.icon_round(
                Rect {
                    x: x + 4,
                    y: y + 4,
                    w: 21,
                    h: 18,
                },
                2,
                0xeaf8ff,
                255,
            );
            row.rect(
                Rect {
                    x: x + 2,
                    y: y + 9,
                    w: 12,
                    h: 5,
                },
                0xd1edff,
            );
            let t = ((row.physical_y - (y + 13) * row.scale) * 255 / (14 * row.scale)).clamp(0, 255)
                as u8;
            row.icon_round(
                Rect {
                    x: x + 1,
                    y: y + 13,
                    w: 28,
                    h: 14,
                },
                3,
                ui::blend(0xf3fbff, 0xa3d8ef, t),
                255,
            );
            row.rect(
                Rect {
                    x: x + 4,
                    y: y + 14,
                    w: 22,
                    h: 1,
                },
                0xffffff,
            );
        }
        App::Video => {
            row.icon_triangle(
                [(x + 11, y + 6), (x + 11, y + 28), (x + 26, y + 17)],
                0x7430ac,
            );
            row.icon_triangle(
                [(x + 10, y + 4), (x + 10, y + 26), (x + 25, y + 15)],
                0xfff8ff,
            );
        }
        App::Photos => {
            row.icon_round(
                Rect {
                    x: x + 2,
                    y: y + 4,
                    w: 26,
                    h: 23,
                },
                4,
                0xf0f7fa,
                255,
            );
            row.icon_round(
                Rect {
                    x: x + 18,
                    y: y + 8,
                    w: 5,
                    h: 5,
                },
                2,
                0xe9a457,
                255,
            );
            row.icon_triangle(
                [(x + 4, y + 24), (x + 12, y + 12), (x + 22, y + 24)],
                0x4b858b,
            );
            row.icon_triangle(
                [(x + 15, y + 24), (x + 22, y + 16), (x + 26, y + 24)],
                0x6aa0ab,
            );
        }
        App::Store => {
            row.line((x + 7, y + 26), (x + 18, y + 4), 0xffffff);
            row.line((x + 18, y + 4), (x + 29, y + 26), 0xffffff);
            row.line((x + 8, y + 20), (x + 28, y + 20), 0xffffff);
        }
        App::Music => {
            row.line((x + 12, y + 7), (x + 12, y + 25), 0xffffff);
            row.line((x + 26, y + 3), (x + 26, y + 21), 0xffffff);
            row.line((x + 12, y + 7), (x + 26, y + 3), 0xffffff);
            row.icon_round(
                Rect {
                    x: x + 4,
                    y: y + 22,
                    w: 10,
                    h: 7,
                },
                3,
                0xffffff,
                255,
            );
            row.icon_round(
                Rect {
                    x: x + 18,
                    y: y + 18,
                    w: 10,
                    h: 7,
                },
                3,
                0xffffff,
                255,
            );
        }
        App::Weather => {
            row.icon_round(Rect { x: x + 17, y: y + 3, w: 17, h: 17 }, 8, 0xf6d580, 255);
            row.icon_round(Rect { x: x + 3, y: y + 15, w: 31, h: 13 }, 6, 0xf0f6ff, 255);
            row.icon_round(Rect { x: x + 10, y: y + 9, w: 17, h: 18 }, 8, 0xf0f6ff, 255);
        }
        App::Whiteboard => {
            row.rect(Rect { x: x + 3, y: y + 5, w: 31, h: 24 }, 0xf3f5f8);
            row.rect(Rect { x: x + 7, y: y + 9, w: 10, h: 10 }, 0xffd55e);
            row.rect(Rect { x: x + 22, y: y + 15, w: 8, h: 9 }, 0x86b9ed);
            row.line((x + 16, y + 20), (x + 23, y + 22), 0x42566c);
        }
        App::Notes => {
            row.icon_round(
                Rect {
                    x: x + 6,
                    y: y + 3,
                    w: 25,
                    h: 29,
                },
                4,
                0xfff9e7,
                255,
            );
            row.rect(
                Rect {
                    x: x + 6,
                    y: y + 3,
                    w: 25,
                    h: 7,
                },
                0xffd24c,
            );
            for dy in [14, 20, 26] {
                row.rect(
                    Rect {
                        x: x + 10,
                        y: y + dy,
                        w: 17,
                        h: 1,
                    },
                    0xb8aa84,
                );
            }
        }
        App::Mines => {
            for (dx, dy) in [
                (0, -13),
                (9, -9),
                (13, 0),
                (9, 9),
                (0, 13),
                (-9, 9),
                (-13, 0),
                (-9, -9),
            ] {
                row.line(
                    (x + 15 + dx / 2, y + 15 + dy / 2),
                    (x + 15 + dx, y + 15 + dy),
                    0xf0fff8,
                );
            }
            row.icon_round(
                Rect {
                    x: x + 5,
                    y: y + 5,
                    w: 20,
                    h: 20,
                },
                10,
                0xf0fff8,
                255,
            );
            row.icon_round(
                Rect {
                    x: x + 8,
                    y: y + 8,
                    w: 14,
                    h: 14,
                },
                7,
                0x24555b,
                255,
            );
            row.icon_round(
                Rect {
                    x: x + 10,
                    y: y + 10,
                    w: 5,
                    h: 5,
                },
                2,
                0x8ebcb3,
                255,
            );
        }
        App::Arcade => {
            row.icon_round(
                Rect {
                    x,
                    y: y + 7,
                    w: 30,
                    h: 16,
                },
                5,
                0xf1fff9,
                255,
            );
            row.rect(
                Rect {
                    x: x + 7,
                    y: y + 10,
                    w: 3,
                    h: 10,
                },
                0x354879,
            );
            row.rect(
                Rect {
                    x: x + 4,
                    y: y + 13,
                    w: 9,
                    h: 3,
                },
                0x354879,
            );
            row.icon_round(
                Rect {
                    x: x + 21,
                    y: y + 11,
                    w: 4,
                    h: 4,
                },
                2,
                0x407c82,
                255,
            );
            row.icon_round(
                Rect {
                    x: x + 17,
                    y: y + 16,
                    w: 4,
                    h: 4,
                },
                2,
                0x407c82,
                255,
            );
        }
        App::Tetris => {
            for (dx, dy, color) in [
                (0, 0, 0xfff1cc),
                (1, 0, 0xe9f5ff),
                (1, 1, 0xbdeaff),
                (2, 1, 0xffddeb),
            ] {
                row.icon_round(
                    Rect {
                        x: x + 2 + dx * 9,
                        y: y + 7 + dy * 9,
                        w: 8,
                        h: 8,
                    },
                    2,
                    color,
                    255,
                );
                row.rect(
                    Rect {
                        x: x + 4 + dx * 9,
                        y: y + 8 + dy * 9,
                        w: 4,
                        h: 1,
                    },
                    0xffffff,
                );
            }
        }
        App::Browser => {
            let t = ((row.physical_y - y * row.scale) * 255 / (30 * row.scale)).clamp(0, 255) as u8;
            let blue = ui::blend(0x70d4f1, 0x2359a2, t);
            row.icon_round(Rect { x, y, w: 30, h: 30 }, 15, 0xf2fcff, 255);
            row.icon_round(
                Rect {
                    x: x + 2,
                    y: y + 2,
                    w: 26,
                    h: 26,
                },
                13,
                blue,
                255,
            );
            row.icon_round(
                Rect {
                    x: x + 8,
                    y: y + 3,
                    w: 14,
                    h: 24,
                },
                7,
                0xd2f4ff,
                255,
            );
            row.icon_round(
                Rect {
                    x: x + 9,
                    y: y + 3,
                    w: 12,
                    h: 24,
                },
                6,
                blue,
                255,
            );
            row.line((x + 3, y + 15), (x + 27, y + 15), 0xd2f4ff);
            row.line((x + 5, y + 9), (x + 25, y + 9), 0xc3efff);
            row.line((x + 5, y + 21), (x + 25, y + 21), 0xc3efff);
        }
        App::Settings => {
            let t = ((row.physical_y - y * row.scale) * 255 / (30 * row.scale)).clamp(0, 255) as u8;
            let metal = ui::blend(0xfcfdff, 0xb0bfd0, t);
            for (dx, dy) in [
                (0, -13),
                (9, -9),
                (13, 0),
                (9, 9),
                (0, 13),
                (-9, 9),
                (-13, 0),
                (-9, -9),
            ] {
                row.icon_round(
                    Rect {
                        x: x + 13 + dx,
                        y: y + 13 + dy,
                        w: 5,
                        h: 5,
                    },
                    1,
                    metal,
                    255,
                );
            }
            row.icon_round(
                Rect {
                    x: x + 3,
                    y: y + 3,
                    w: 24,
                    h: 24,
                },
                12,
                metal,
                255,
            );
            row.icon_round(
                Rect {
                    x: x + 6,
                    y: y + 6,
                    w: 18,
                    h: 18,
                },
                9,
                0x596c80,
                255,
            );
            row.icon_round(
                Rect {
                    x: x + 8,
                    y: y + 8,
                    w: 14,
                    h: 14,
                },
                7,
                metal,
                255,
            );
            row.icon_round(
                Rect {
                    x: x + 11,
                    y: y + 11,
                    w: 8,
                    h: 8,
                },
                4,
                0x46586b,
                255,
            );
        }
        App::Mail => {
            let t = ((row.physical_y - (y + 5) * row.scale) * 255 / (21 * row.scale)).clamp(0, 255)
                as u8;
            row.icon_round(
                Rect {
                    x,
                    y: y + 7,
                    w: 30,
                    h: 21,
                },
                3,
                0x176cb2,
                255,
            );
            row.icon_round(
                Rect {
                    x,
                    y: y + 5,
                    w: 30,
                    h: 21,
                },
                3,
                ui::blend(0xffffff, 0xd0e6f5, t),
                255,
            );
            row.line((x + 2, y + 24), (x + 12, y + 16), 0xa5c5e1);
            row.line((x + 28, y + 24), (x + 18, y + 16), 0xa5c5e1);
            row.line((x + 2, y + 7), (x + 15, y + 17), 0x6c9ac5);
            row.line((x + 15, y + 17), (x + 28, y + 7), 0x6c9ac5);
        }
        App::Terminal => {
            row.icon_round(
                Rect {
                    x: icon.x + 5,
                    y: icon.y + 6,
                    w: icon.w - 10,
                    h: icon.h - 12,
                },
                8,
                0x505861,
                255,
            );
            let t = ((row.physical_y - icon.y * row.scale) * 255 / (icon.h * row.scale))
                .clamp(0, 255) as u8;
            row.icon_round(
                Rect {
                    x: icon.x + 6,
                    y: icon.y + 7,
                    w: icon.w - 12,
                    h: icon.h - 14,
                },
                7,
                ui::blend(0x2c333b, 0x11151b, t),
                255,
            );
            row.line((x + 5, y + 8), (x + 13, y + 15), 0xf3f7fb);
            row.line((x + 13, y + 15), (x + 5, y + 22), 0xf3f7fb);
            row.line((x + 17, y + 22), (x + 27, y + 22), 0xf3f7fb);
        }
        App::Welcome => row.text(x + 7, y + 5, "M", 0x46586b),
    }
}
pub fn grid_icon(row: &mut Row<'_>, icon: Rect) {
    for y in 0..3 {
        for x in 0..3 {
            row.icon_round(
                Rect {
                    x: icon.x + (icon.w - 28) / 2 + x * 10,
                    y: icon.y + (icon.h - 28) / 2 + y * 10,
                    w: 8,
                    h: 8,
                },
                2,
                [
                    0xff665a, 0xffb744, 0x32ca75, 0x2ca8f6, 0x9370ed, 0x00b8ad, 0xef6aab, 0xe7ba39,
                    0x748aa5,
                ][(y * 3 + x) as usize],
                255,
            );
        }
    }
}

pub fn trash_icon(row: &mut Row<'_>, icon: Rect) {
    let x = icon.x + (icon.w - 28) / 2;
    let y = icon.y + (icon.h - 34) / 2;
    let t = ((row.physical_y - y * row.scale) * 255 / (34 * row.scale)).clamp(0, 255) as u8;
    row.icon_round(
        Rect {
            x: x + 5,
            y: y + 9,
            w: 18,
            h: 24,
        },
        4,
        ui::blend(0xc6d3df, 0x73889f, t),
        255,
    );
    row.icon_round(
        Rect {
            x: x + 2,
            y: y + 5,
            w: 24,
            h: 5,
        },
        2,
        0x60778e,
        255,
    );
    row.line((x + 5, y + 7), (x + 23, y + 7), 0xe8f0f6);
    for n in 0..3 {
        row.line((x + 8 + n * 6, y + 13), (x + 9 + n * 5, y + 28), 0xe2ebf3);
    }
    row.line((x + 7, y + 18), (x + 21, y + 18), 0x8299ae);
    row.line((x + 8, y + 24), (x + 20, y + 24), 0x8299ae);
}

pub fn search_draw(row: &mut Row<'_>, search: &minik_apps::quick_search::Search, accent: u32) {
    if !search.open {
        return;
    }
    let r = search.bounds();
    row.rounded(
        Rect {
            x: r.x - 4,
            y: r.y + 6,
            w: r.w + 8,
            h: r.h + 6,
        },
        20,
        0,
        80,
    );
    row.icon_round(r, 16, 0x718595, 255);
    row.icon_round(
        Rect {
            x: r.x + 1,
            y: r.y + 1,
            w: r.w - 2,
            h: r.h - 2,
        },
        15,
        0x252d36,
        255,
    );
    row.icon_round(
        Rect {
            x: r.x + 12,
            y: r.y + 12,
            w: r.w - 24,
            h: 52,
        },
        10,
        0x333e49,
        255,
    );
    row.circle(r.x + 32, r.y + 35, 8, 0xb5c5d4);
    row.circle(r.x + 32, r.y + 35, 6, 0x333e49);
    row.line((r.x + 38, r.y + 41), (r.x + 45, r.y + 48), 0xb5c5d4);
    let text = if search.query().is_empty() {
        "Search applications"
    } else {
        search.query()
    };
    let mut start = text.len();
    let mut width = 0;
    for byte in text.bytes().rev() {
        let advance = ui::ui_advance(byte);
        if width + advance > r.w - 88 {
            break;
        }
        width += advance;
        start -= 1;
    }
    row.text(
        r.x + 60,
        r.y + 28,
        &text[start..],
        if search.query().is_empty() {
            0xabb9c7
        } else {
            0xf3f7fb
        },
    );
    if search.count == 0 {
        row.text(r.x + 24, r.y + 92, "No matching applications", 0xb5c5d4);
    }
    for index in search.first..(search.first + 6).min(search.count) {
        let item = search.item(index);
        if row.y < item.y || row.y >= item.y + item.h {
            continue;
        }
        if index == search.selected {
            row.icon_round(item, 8, accent, 255);
        }
        let app = search.app(index).expect("bounded result");
        let icon = Rect {
            x: item.x + 6,
            y: item.y + 2,
            w: 38,
            h: 38,
        };
        icon_plate(row, Some(app), icon);
        icon_draw(row, app, icon);
        row.text(item.x + 58, item.y + 10, app.title(), 0xf3f7fb);
        row.sized_text(
            item.x + item.w - 100,
            item.y + 13,
            "Application",
            0xabb9c7,
            12,
        );
    }
    row.sized_text(
        r.x + 20,
        r.y + r.h - 26,
        if search.full {
            "64-character limit | Backspace edits"
        } else {
            "Up/Down select | Enter opens | Esc closes | F4"
        },
        0xabb9c7,
        12,
    );
}
