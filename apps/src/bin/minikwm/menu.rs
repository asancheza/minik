use super::{App, Rect, Row};

#[derive(Clone, Copy)]
pub enum Action {
    Applications,
    Settings,
    Hide,
    Zoom,
    Fullscreen,
    Next,
    Desktop,
    Widgets,
    Key(u16, &'static [u8]),
    Compose,
    ConfirmQuit,
    Cancel,
    Quit,
}

const HEADERS: [(&str, i32, i32); 7] = [
    ("Minik", 12, 64),
    ("", 196, 112),
    ("File", 314, 44),
    ("Edit", 364, 44),
    ("View", 414, 48),
    ("Window", 468, 70),
    ("Help", 544, 48),
];

#[derive(Default)]
pub struct Menu {
    pub open: Option<usize>,
    selected: usize,
    confirming: bool,
}

impl Menu {
    fn items(&self, app: App) -> &'static [(&'static str, Action)] {
        match self.open {
            Some(0) if self.confirming => &[
                ("Cancel", Action::Cancel),
                ("Quit desktop (unsent work lost)", Action::Quit),
            ],
            Some(0) => &[
                ("Applications", Action::Applications),
                ("Settings", Action::Settings),
                ("Quit desktop...", Action::ConfirmQuit),
            ],
            Some(1) => &[
                ("Hide window (keep state)", Action::Hide),
                ("Applications", Action::Applications),
            ],
            Some(2) => match app {
                App::Files => &[
                    ("Open selected", Action::Key(0, b"\r")),
                    ("Parent folder", Action::Key(0, b"\x08")),
                    ("Refresh", Action::Key(0, b"r")),
                    ("Close window (keep state)", Action::Hide),
                    ("Move selected to Trash...", Action::Key(0, b"t")),
                    ("Open Trash", Action::Key(0, b"g")),
                    ("Restore selected from Trash", Action::Key(0, b"u")),
                    ("Empty Trash...", Action::Key(0, b"e")),
                    ("Repair safe pending metadata", Action::Key(0, b"h")),
                ],
                App::Browser => &[
                    ("Reload current page", Action::Key(0, b"r")),
                    ("Close window (keep state)", Action::Hide),
                ],
                App::Mail => &[
                    ("Compose message", Action::Compose),
                    ("Close window (keep state)", Action::Hide),
                ],
                _ => &[("Close window (keep state)", Action::Hide)],
            },
            Some(3) => match app {
                App::Files => &[
                    ("Copy selected", Action::Key(0, b"c")),
                    ("Move selected", Action::Key(0, b"x")),
                    ("Paste to destination...", Action::Key(0, b"v")),
                ],
                App::Browser => &[("Focus address", Action::Key(0, b"\x0c"))],
                App::Video => &[
                    ("Play / pause", Action::Key(0, b"p")),
                    ("Restart", Action::Key(0, b"r")),
                ],
                App::Mines | App::Tetris => &[("Restart game", Action::Key(0, b"r"))],
                App::Mail => &[("Compose message", Action::Compose)],
                App::Settings => &[("Search settings", Action::Key(0, b"/"))],
                _ => &[],
            },
            Some(4) => &[
                ("Zoom / restore window", Action::Zoom),
                ("Fullscreen / restore", Action::Fullscreen),
                ("Show desktop", Action::Desktop),
                ("Show / hide widgets", Action::Widgets),
            ],
            Some(5) => &[
                ("Minimize window", Action::Hide),
                ("Next window", Action::Next),
                ("Show desktop", Action::Desktop),
            ],
            _ => &[],
        }
    }

    pub fn bar(x: i32, y: i32) -> bool {
        (0..40).contains(&y) && (0..600).contains(&x)
    }

    pub fn close(&mut self) {
        self.open = None;
        self.confirming = false;
        self.selected = 0;
    }
    pub fn confirming(&self) -> bool {
        self.confirming
    }

    fn choose(&mut self, app: App) -> Option<Action> {
        let action = self.items(app).get(self.selected)?.1;
        if matches!(action, Action::ConfirmQuit) {
            self.confirming = true;
            self.open = Some(0);
            self.selected = 0;
            None
        } else {
            self.close();
            Some(action)
        }
    }

    pub fn key(&mut self, code: u64, app: App) -> Option<Action> {
        if code & 128 != 0 {
            return None;
        }
        if code == 60 {
            if self.open.is_some() {
                self.close();
            } else {
                self.open = Some(0);
            }
            return None;
        }
        let group = self.open?;
        match code {
            1 => self.close(),
            0x14b | 0x14d => {
                self.open = Some((group + if code == 0x14b { 6 } else { 1 }) % 7);
                self.selected = 0;
                self.confirming = false;
            }
            0x148 => self.selected = self.selected.saturating_sub(1),
            0x150 => {
                self.selected = (self.selected + 1).min(self.items(app).len().saturating_sub(1))
            }
            0x147 => self.selected = 0,
            28 | 0x11c => return self.choose(app),
            _ => {}
        }
        None
    }

    pub fn click(&mut self, x: i32, y: i32, app: App) -> Option<Action> {
        if super::launcher::Launcher::menu(x, y) {
            self.close();
            return Some(Action::Applications);
        }
        if (0..40).contains(&y) {
            for (index, (_, left, width)) in HEADERS.iter().enumerate() {
                if (*left..*left + *width).contains(&x) {
                    let open = (self.open != Some(index)).then_some(index);
                    self.close();
                    self.open = open;
                    return None;
                }
            }
        }
        if let Some(group) = self.open {
            let bounds = self.bounds();
            if group != 6 && bounds.contains(x, y) && y >= 48 {
                self.selected = ((y - 48) / 30) as usize;
                if self.selected < self.items(app).len() {
                    return self.choose(app);
                }
            }
        }
        self.close();
        None
    }

    fn bounds(&self) -> Rect {
        Rect {
            x: HEADERS[self.open.unwrap_or(0)].1,
            y: 40,
            w: 312,
            h: 164,
        }
    }

    pub fn draw(&self, row: &mut Row<'_>, app: App, visible: bool) {
        row.text(84, 9, "Applications", 0xe5e6ef);
        for (index, (label, left, width)) in HEADERS.iter().enumerate() {
            if self.open == Some(index) {
                row.rounded(
                    Rect {
                        x: *left,
                        y: 4,
                        w: *width,
                        h: 32,
                    },
                    6,
                    0x537de8,
                    220,
                );
            }
            row.text(
                *left + 6,
                9,
                if index == 1 {
                    if visible {
                        app.title()
                    } else {
                        "Desktop"
                    }
                } else {
                    label
                },
                0xf2f2f5,
            );
        }
        let Some(group) = self.open else { return };
        let items = self.items(app);
        let mut bounds = self.bounds();
        bounds.h = if group == 6 {
            164
        } else {
            16 + items.len().max(1) as i32 * 30
        };
        row.rounded(
            Rect {
                x: bounds.x + 3,
                y: bounds.y + 5,
                ..bounds
            },
            10,
            0,
            70,
        );
        row.rounded(bounds, 10, 0x282c37, 248);
        if group == 6 {
            for (index, line) in [
                "F1  Applications",
                "F2  Menus / arrows / Enter",
                "F6  Focus next window",
                "F11 Fullscreen / restore",
                "F10 Quit desktop",
            ]
            .iter()
            .enumerate()
            {
                row.text(bounds.x + 14, 48 + index as i32 * 30, line, 0xe5e6ef);
            }
        } else if items.is_empty() {
            row.text(
                bounds.x + 14,
                48,
                "No editing actions for this app",
                0xb5b7c5,
            );
        } else {
            for (index, (label, _)) in items.iter().enumerate() {
                let y = 48 + index as i32 * 30;
                if self.selected == index {
                    row.rounded(
                        Rect {
                            x: bounds.x + 6,
                            y,
                            w: bounds.w - 12,
                            h: 28,
                        },
                        5,
                        0x537de8,
                        255,
                    );
                }
                row.text(bounds.x + 14, y + 3, label, 0xf2f2f5);
            }
        }
    }
}
