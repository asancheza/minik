use super::{controls, ui, App, Rect, Row};

#[derive(Clone, Copy)]
pub struct Context {
    pub app: App,
    pub visible: bool,
    pub music: bool,
    pub width: i32,
}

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
    Theme,
    OpenMusic,
    Music(&'static [u8]),
    Volume(u16),
    Key(u16, &'static [u8]),
    Compose,
    ConfirmQuit,
    Cancel,
    Quit,
    Workspace(u8),
    MoveWorkspace(u8),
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
    fn header(context: Context, index: usize) -> Rect {
        if index == 7 {
            return controls::toggle_rect(context.width);
        }
        let title = if context.visible {
            context.app.title()
        } else {
            "Desktop"
        };
        let app_width = (title.bytes().map(ui::ui_advance).sum::<i32>() + 16).max(112);
        let (_, left, width) = HEADERS[index];
        Rect {
            x: left + if index >= 2 { app_width - 112 } else { 0 },
            y: 0,
            w: if index == 1 { app_width } else { width },
            h: 32,
        }
    }

    fn shown_header(context: Context, index: usize) -> bool {
        index < 2
            || index == 7
            || Self::header(context, index).x + Self::header(context, index).w
                <= controls::toggle_rect(context.width).x - 12
    }

    fn items(&self, context: Context) -> &'static [(&'static str, Action)] {
        let app = context.app;
        if !context.visible {
            match self.open {
                Some(1) => return &[("Applications", Action::Applications)],
                Some(2 | 3 | 5) => return &[],
                Some(4) => {
                    return &[
                        ("Show desktop", Action::Desktop),
                        ("Show / hide widgets", Action::Widgets),
                    ]
                }
                _ => (),
            }
        }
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
                App::Music => &[
                    ("Minimize window (keep playback)", Action::Hide),
                    ("Stop playback", Action::Key(0, b"s")),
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
                App::Arcade => &[
                    ("Choose game", Action::Key(0, b"g")),
                    ("Restart game", Action::Key(0, b"r")),
                    ("Pause / resume", Action::Key(0, b"p")),
                ],
                App::Mail => &[("Compose message", Action::Compose)],
                App::Settings => &[("Search settings", Action::Key(0, b"/"))],
                App::Music => &[
                    ("Play / pause", Action::Key(0, b" ")),
                    ("Previous track", Action::Key(0, b"b")),
                    ("Next track", Action::Key(0, b"n")),
                    ("Repeat on / off", Action::Key(0, b"r")),
                ],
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
                ("Desktop 1", Action::Workspace(0)),
                ("Desktop 2", Action::Workspace(1)),
                ("Desktop 3", Action::Workspace(2)),
                ("Desktop 4", Action::Workspace(3)),
                ("Move window to desktop 1", Action::MoveWorkspace(0)),
                ("Move window to desktop 2", Action::MoveWorkspace(1)),
                ("Move window to desktop 3", Action::MoveWorkspace(2)),
                ("Move window to desktop 4", Action::MoveWorkspace(3)),
            ],
            Some(7) => &[
                ("Appearance", Action::Theme),
                ("Desktop widgets", Action::Widgets),
                ("System settings", Action::Settings),
                ("Open Music", Action::OpenMusic),
                ("Play / pause", Action::Music(b" ")),
                ("Mute / unmute", Action::Music(b"m")),
                ("Volume down", Action::Music(b"-")),
                ("Volume up", Action::Music(b"+")),
            ],
            _ => &[],
        }
    }

    pub fn bar(x: i32, y: i32) -> bool {
        (0..32).contains(&y) && x >= 0
    }

    pub fn close(&mut self) {
        self.open = None;
        self.confirming = false;
        self.selected = 0;
    }
    pub fn confirming(&self) -> bool {
        self.confirming
    }

    fn finish(&mut self, action: Action) -> Option<Action> {
        if matches!(action, Action::ConfirmQuit) {
            self.confirming = true;
            self.open = Some(0);
            self.selected = 0;
            None
        } else {
            if self.open != Some(7) || matches!(action, Action::Settings | Action::OpenMusic) {
                self.close();
            }
            Some(action)
        }
    }

    fn choose(&mut self, context: Context) -> Option<Action> {
        if self.open == Some(7) && self.selected >= 4 && !context.music {
            return None;
        }
        let action = self.items(context).get(self.selected)?.1;
        self.finish(action)
    }

    pub fn key(&mut self, code: u64, context: Context) -> Option<Action> {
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
                self.open = Some((group + if code == 0x14b { 7 } else { 1 }) % 8);
                self.selected = 0;
                self.confirming = false;
            }
            0x148 => self.selected = self.selected.saturating_sub(1),
            0x150 => {
                self.selected = (self.selected + 1).min(self.items(context).len().saturating_sub(1))
            }
            0x147 => self.selected = 0,
            28 | 0x11c => return self.choose(context),
            _ => {}
        }
        None
    }

    pub fn click(&mut self, x: i32, y: i32, context: Context) -> Option<Action> {
        if super::launcher::Launcher::menu(x, y) {
            self.close();
            return Some(Action::Applications);
        }
        if (0..32).contains(&y) {
            for index in 0..8 {
                if !Self::shown_header(context, index) {
                    continue;
                }
                let header = Self::header(context, index);
                if header.contains(x, y) {
                    let open = (self.open != Some(index)).then_some(index);
                    self.close();
                    self.open = open;
                    return None;
                }
            }
        }
        if let Some(group) = self.open {
            if group == 7 && controls::bounds(context.width).contains(x, y) {
                if let Some(action) = controls::click(context.width, x, y, context.music) {
                    return self.finish(action);
                }
                return None;
            }
            let bounds = self.bounds(context);
            if group != 6 && bounds.contains(x, y) && y >= 48 {
                self.selected = ((y - 48) / 30) as usize;
                if self.selected < self.items(context).len() {
                    return self.choose(context);
                }
            }
        }
        self.close();
        None
    }

    pub fn hover(&mut self, x: i32, y: i32, context: Context) -> bool {
        let before = (self.open, self.selected);
        if self.open.is_none() || self.confirming {
            return false;
        }
        if (0..32).contains(&y) {
            for index in 0..8 {
                if !Self::shown_header(context, index) {
                    continue;
                }
                if Self::header(context, index).contains(x, y) {
                    self.open = Some(index);
                    self.selected = 0;
                    break;
                }
            }
        } else if self.open == Some(7) {
            if let Some(index) = controls::item_at(context.width, x, y) {
                self.selected = index;
            }
        } else if self.bounds(context).contains(x, y) && y >= 48 {
            let index = ((y - 48) / 30) as usize;
            if index < self.items(context).len() {
                self.selected = index;
            }
        }
        before != (self.open, self.selected)
    }

    fn bounds(&self, context: Context) -> Rect {
        Rect {
            x: Self::header(context, self.open.unwrap_or(0))
                .x
                .clamp(0, (context.width - 312).max(0)),
            y: 40,
            w: 312,
            h: if self.open == Some(6) {
                164
            } else {
                16 + self.items(context).len().max(1) as i32 * 30
            },
        }
    }

    pub fn damage(&self, context: Context) -> Rect {
        let bounds = if self.open == Some(7) {
            controls::bounds(context.width)
        } else {
            self.bounds(context)
        };
        Rect {
            w: bounds.w + 6,
            h: bounds.h + 8,
            ..bounds
        }
    }

    pub fn draw(
        &self,
        row: &mut Row<'_>,
        context: Context,
        state: controls::State<'_>,
        accent: u32,
    ) {
        row.rounded(
            Rect {
                x: 0,
                y: 31,
                w: context.width,
                h: 1,
            },
            1,
            0xd4e3ff,
            35,
        );
        row.text(84, 7, "Applications", 0xe5e6ef);
        for (index, (label, _, _)) in HEADERS.iter().enumerate() {
            let header = Self::header(context, index);
            if !Self::shown_header(context, index) {
                continue;
            }
            if self.open == Some(index) {
                row.rounded(
                    Rect {
                        x: header.x,
                        y: 4,
                        w: header.w,
                        h: 24,
                    },
                    6,
                    accent,
                    255,
                );
            }
            let text = if index == 1 {
                if context.visible {
                    context.app.title()
                } else {
                    "Desktop"
                }
            } else {
                label
            };
            let color = if !context.visible && matches!(index, 2 | 3 | 5) {
                0xa3acbd
            } else {
                0xf2f2f5
            };
            row.text(header.x + 6, 7, text, color);
            if index <= 1 {
                row.text(header.x + 7, 7, text, color);
            }
        }
        let button = Self::header(context, 7);
        row.icon_round(
            Rect {
                y: 4,
                h: 24,
                ..button
            },
            7,
            if self.open == Some(7) {
                0x537de8
            } else {
                0x748aa9
            },
            180,
        );
        for (offset, knob) in [(10, 8), (18, 17)] {
            row.line((button.x + 7, offset), (button.x + 25, offset), 0xf2f5fb);
            row.circle(button.x + knob, offset, 3, 0xf2f5fb);
        }
        let Some(group) = self.open else { return };
        if group == 7 {
            controls::draw(row, context.width, state, self.selected);
            return;
        }
        let items = self.items(context);
        let bounds = self.bounds(context);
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
        row.icon_round(bounds, 10, 0x617382, 255);
        row.icon_round(
            Rect {
                x: bounds.x + 1,
                y: bounds.y + 1,
                w: bounds.w - 2,
                h: bounds.h - 2,
            },
            9,
            0x18232d,
            255,
        );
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
                if context.visible {
                    "No actions for this app"
                } else {
                    "No visible window"
                },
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
                        accent,
                        255,
                    );
                }
                row.text(bounds.x + 14, y + 3, label, 0xf2f2f5);
            }
        }
    }
}
