use super::{controls, ui, App, Rect, Row};

#[derive(Clone, Copy)]
pub struct Context {
    pub app: App,
    pub visible: bool,
    pub music: bool,
    pub audio: bool,
    pub width: i32,
    pub external: bool,
    pub local: bool,
    pub address: bool,
    pub blocked: bool,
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
    Recorder,
    Theme,
    OpenMusic,
    Music(&'static [u8]),
    Volume(u16),
    MasterMute,
    MasterStep(bool),
    Focus(u8),
    Key(u16, &'static [u8]),
    ClientKey(u16, &'static [u8]),
    TerminalInput(&'static [u8]),
    Unavailable,
    Compose,
    ConfirmQuit,
    Cancel,
    Quit,
    Workspace(u8),
    MoveWorkspace(u8),
    Open(App),
    Menu(u8),
}

const SHORTCUTS: &[(u16, &str, Action)] = &[
    (59, "Meta+F1  Shortcut help", Action::Menu(6)),
    (60, "Meta+F2  Menus", Action::Menu(0)),
    (61, "Meta+F3  Control Center", Action::Menu(7)),
    (62, "Meta+F4  Screen Recorder", Action::Recorder),
    (30, "Meta+A   Applications", Action::Applications),
    (15, "Meta+Tab Next window", Action::Next),
    (35, "Meta+H   Minimize window", Action::Hide),
    (44, "Meta+Z   Zoom / restore", Action::Zoom),
    (33, "Meta+F   Fullscreen / restore", Action::Fullscreen),
    (32, "Meta+D   Show desktop", Action::Desktop),
    (17, "Meta+W   Widgets", Action::Widgets),
    (20, "Meta+T   Appearance", Action::Theme),
];

fn local_shortcuts(app: App) -> &'static [(u16, &'static str, Action)] {
    match app {
        App::Files => &[
            (24, "Meta+O   Open selected", Action::Key(0, b"\r")),
            (14, "Meta+Backspace Parent folder", Action::Key(0, b"\x08")),
            (19, "Meta+R   Refresh", Action::Key(0, b"r")),
            (46, "Meta+C   Copy selected", Action::Key(0, b"c")),
            (45, "Meta+X   Move selected", Action::Key(0, b"x")),
            (47, "Meta+V   Paste...", Action::Key(0, b"v")),
            (0x153, "Meta+Del Move to Trash...", Action::Key(0, b"t")),
            (34, "Meta+G   Open Trash", Action::Key(0, b"g")),
            (22, "Meta+U   Restore from Trash", Action::Key(0, b"u")),
            (18, "Meta+E   Empty Trash...", Action::Key(0, b"e")),
            (25, "Meta+P   Repair Trash metadata", Action::Key(0, b"h")),
        ],
        App::Browser => &[
            (38, "Meta+L   Focus address", Action::Key(0, b"\x0c")),
            (19, "Meta+R   Reload", Action::Key(0, b"r")),
        ],
        App::Settings => &[(38, "Meta+L   Search settings", Action::Key(0, b"/"))],
        App::Mail => &[(49, "Meta+N   Compose message", Action::Compose)],
        App::Music => &[
            (25, "Meta+P   Play / pause", Action::Key(0, b" ")),
            (48, "Meta+B   Previous track", Action::Key(0, b"b")),
            (49, "Meta+N   Next track", Action::Key(0, b"n")),
            (19, "Meta+R   Repeat", Action::Key(0, b"r")),
            (31, "Meta+S   Stop", Action::Key(0, b"s")),
        ],
        App::PhotoBooth => &[
            (18, "Meta+E   Local endpoint", Action::Key(0, b"e")),
            (25, "Meta+P   Pair companion", Action::Key(0, b"p")),
            (19, "Meta+R   Start preview", Action::Key(0, b"r")),
            (31, "Meta+S   Stop preview", Action::Key(0, b"s")),
        ],
        App::VoiceMemos => &[
            (19, "Meta+R   Record microphone", Action::Key(0, b"r")),
            (25, "Meta+P   Play / pause", Action::Key(0, b" ")),
            (31, "Meta+S   Save recording", Action::Key(0, b"s")),
            (49, "Meta+N   Rename recording", Action::Key(0, b"n")),
            (38, "Meta+L   Search titles", Action::Key(0, b"/")),
        ],
        App::Video => &[
            (38, "Meta+L   Open video URL", Action::Key(0, b"\x0c")),
            (25, "Meta+P   Play / pause", Action::Key(0, b"p")),
            (19, "Meta+R   Restart / reload", Action::Key(0, b"r")),
        ],
        App::Arcade => &[
            (25, "Meta+P   Play / pause", Action::Key(0, b"p")),
            (19, "Meta+R   Restart", Action::Key(0, b"r")),
        ],
        App::Mines | App::Tetris => &[(19, "Meta+R   Restart game", Action::Key(0, b"r"))],
        App::Office => &[
            (49, "Meta+N   New document / sheet", Action::ClientKey(0, b"\x0e")),
            (24, "Meta+O   Open document / sheet", Action::ClientKey(0, b"\x0f")),
            (31, "Meta+S   Save document / sheet", Action::ClientKey(0, b"\x13")),
            (44, "Meta+Z   Undo", Action::ClientKey(0, b"\x1a")),
            (21, "Meta+Y   Redo", Action::ClientKey(0, b"\x19")),
            (45, "Meta+X   Cut", Action::ClientKey(0, b"\x18")),
            (46, "Meta+C   Copy", Action::ClientKey(0, b"\x03")),
            (47, "Meta+V   Paste", Action::ClientKey(0, b"\x16")),
        ],
        App::TextEditor => &[
            (24, "Meta+O   Open path", Action::ClientKey(0, b"\x0f")),
            (31, "Meta+S   Save", Action::ClientKey(0, b"\x13")),
        ],
        App::Weather => &[
            (38, "Meta+L   Search city", Action::Key(0, b"\x0c")),
            (19, "Meta+R   Refresh weather", Action::Key(0, b"\x12")),
            (25, "Meta+P   Pin / remove widget", Action::Key(0, b"\x10")),
            (22, "Meta+U   Celsius / Fahrenheit", Action::Key(0, b"\x15")),
        ],
        App::Whiteboard => &[
            (49, "Meta+N   New board", Action::Key(0, b"\x0e")),
            (24, "Meta+O   Open board", Action::Key(0, b"\x0f")),
            (31, "Meta+S   Save board", Action::Key(0, b"\x13")),
        ],
        App::Notes => &[
            (49, "Meta+N   New note", Action::Key(0, b"\x0e")),
            (31, "Meta+S   Save note", Action::Key(0, b"\x13")),
            (38, "Meta+L   Focus note list", Action::Key(0, b"\x0c")),
        ],
        _ => &[],
    }
}

pub fn available(action: Action, context: Context) -> bool {
    if context.blocked
        && matches!(
            action,
            Action::Hide | Action::Zoom | Action::Fullscreen | Action::Next | Action::Desktop
                | Action::Workspace(_) | Action::MoveWorkspace(_) | Action::Open(_)
                | Action::Key(_, _) | Action::ClientKey(_, _) | Action::TerminalInput(_)
                | Action::Compose
        )
    {
        return false;
    }
    match action {
        Action::Unavailable => false,
        Action::Hide | Action::MoveWorkspace(_) => context.visible,
        Action::Zoom | Action::Fullscreen => context.visible && !context.external,
        Action::Key(key, bytes) => context.visible && context.local
            && !(context.app == App::Browser && context.address
                && (bytes == b"r" || matches!(key, 0x149 | 0x151))),
        Action::ClientKey(_, _) => context.visible && context.external,
        Action::TerminalInput(_) => context.visible && context.local && context.app == App::Terminal,
        Action::Compose => context.visible && context.local && context.app == App::Mail,
        Action::Music(_) => context.music,
        Action::Volume(_) | Action::MasterMute | Action::MasterStep(_) => context.audio,
        _ => true,
    }
}

pub fn shortcut(code: u16, context: Context) -> Option<Action> {
    if (2..=11).contains(&code) {
        let action = Action::Open(super::launcher::APPS[(code - 2) as usize]);
        return available(action, context).then_some(action);
    }
    SHORTCUTS
        .iter()
        .chain(if context.local || context.external {
            local_shortcuts(context.app)
        } else {
            &[]
        })
        .find(|(key, _, action)| *key == code && available(*action, context))
        .map(|(_, _, action)| *action)
}

const HEADERS: [(&str, i32, i32); 7] = [
    ("", 12, 32),
    ("", 50, 112),
    ("File", 168, 44),
    ("Edit", 218, 44),
    ("View", 268, 48),
    ("Window", 322, 70),
    ("Help", 398, 48),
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
                ("Screen Recorder", Action::Recorder),
                ("Quit desktop...", Action::ConfirmQuit),
            ],
            Some(1) => &[
                ("Hide window (keep state)", Action::Hide),
                ("Applications", Action::Applications),
            ],
            Some(2) => match app {
                App::Office => &[
                    ("New document / sheet", Action::ClientKey(0, b"\x0e")),
                    ("Open document / sheet...", Action::ClientKey(0, b"\x0f")),
                    ("Save document / sheet", Action::ClientKey(0, b"\x13")),
                    ("Minimize window (keep draft)", Action::Hide),
                ],
                App::TextEditor => &[
                    ("Open path...", Action::ClientKey(0, b"\x0f")),
                    ("Save", Action::ClientKey(0, b"\x13")),
                    ("Minimize window (keep draft)", Action::Hide),
                ],
                App::Weather => &[
                    ("Search city...", Action::Key(0, b"\x0c")),
                    ("Refresh weather", Action::Key(0, b"\x12")),
                    ("Cancel request", Action::Key(0, b"\x1b")),
                    ("Retry saving preferences", Action::Key(0, b"\x13")),
                ],
                App::Whiteboard => &[
                    ("New board", Action::Key(0, b"\x0e")),
                    ("Open local board...", Action::Key(0, b"\x0f")),
                    ("Save board", Action::Key(0, b"\x13")),
                    ("Save board as...", Action::Key(0, b"\x01")),
                    ("Minimize window (keep board)", Action::Hide),
                ],
                App::Notes => &[
                    ("New note", Action::Key(0, b"\x0e")),
                    ("Save note", Action::Key(0, b"\x13")),
                    ("Minimize window (keep draft)", Action::Hide),
                ],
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
                App::Video => &[
                    ("Open URL...", Action::Key(0, b"\x0c")),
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
                App::Office => &[
                    ("Undo", Action::ClientKey(0, b"\x1a")),
                    ("Redo", Action::ClientKey(0, b"\x19")),
                    ("Cut (Office clipboard)", Action::ClientKey(0, b"\x18")),
                    ("Copy (Office clipboard)", Action::ClientKey(0, b"\x03")),
                    ("Paste (Office clipboard)", Action::ClientKey(0, b"\x16")),
                ],
                App::TextEditor => &[
                    ("Delete at cursor", Action::ClientKey(0x153, b"")),
                    ("Cut (not supported)", Action::Unavailable),
                    ("Copy (not supported)", Action::Unavailable),
                    ("Paste (not supported)", Action::Unavailable),
                    ("Undo (not supported)", Action::Unavailable),
                ],
                App::Terminal => &[
                    ("Interrupt foreground (Ctrl+C)", Action::TerminalInput(b"\x03")),
                    ("End of input (Ctrl+D)", Action::TerminalInput(b"\x04")),
                    ("Copy (not supported)", Action::Unavailable),
                    ("Paste (not supported)", Action::Unavailable),
                ],
                App::Whiteboard => &[
                    ("Edit selected text", Action::Key(0, b"\r")),
                    ("Delete selected object", Action::Key(0x153, b"")),
                    ("Finish text edit / cancel", Action::Key(0, b"\x1b")),
                ],
                App::Notes => &[
                    ("Search notes", Action::Key(0, b"\x06")),
                    ("Focus note list", Action::Key(0, b"\x0c")),
                    ("Copy (not supported)", Action::Unavailable),
                    ("Paste (not supported)", Action::Unavailable),
                ],
                App::Files => &[
                    ("Copy selected", Action::Key(0, b"c")),
                    ("Move selected", Action::Key(0, b"x")),
                    ("Paste to destination...", Action::Key(0, b"v")),
                ],
                App::Browser => &[("Focus address", Action::Key(0, b"\x0c"))],
                App::Video => &[
                    ("Open URL...", Action::Key(0, b"\x0c")),
                    ("Play / pause", Action::Key(0, b"p")),
                    ("Restart / reload", Action::Key(0, b"r")),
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
                _ => &[("No edit commands for this app", Action::Unavailable)],
            },
            Some(4) if app == App::Weather => &[
                ("Celsius / Fahrenheit", Action::Key(0, b"\x15")),
                ("Pin / remove Weather widget", Action::Key(0, b"\x10")),
                ("Show / hide widgets", Action::Widgets),
                ("Zoom / restore window", Action::Zoom),
                ("Fullscreen / restore", Action::Fullscreen),
            ],
            Some(4) if app == App::Whiteboard => &[
                ("Zoom canvas in", Action::Key(0x149, b"")),
                ("Zoom canvas out", Action::Key(0x151, b"")),
                ("Reset canvas view", Action::Key(0x147, b"")),
                ("Zoom / restore window", Action::Zoom),
                ("Fullscreen / restore", Action::Fullscreen),
            ],
            Some(4) if app == App::Browser => &[
                ("Page up", Action::Key(0x149, b"")),
                ("Page down", Action::Key(0x151, b"")),
                ("Zoom / restore window", Action::Zoom),
                ("Fullscreen / restore", Action::Fullscreen),
                ("Show desktop", Action::Desktop),
                ("Show / hide widgets", Action::Widgets),
            ],
            Some(4) if app == App::TextEditor => &[
                ("Page up", Action::ClientKey(0x149, b"")),
                ("Page down", Action::ClientKey(0x151, b"")),
                ("Zoom (not supported)", Action::Unavailable),
                ("Fullscreen (not supported)", Action::Unavailable),
            ],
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
                ("Mute / unmute system", Action::MasterMute),
                ("System volume down", Action::MasterStep(false)),
                ("System volume up", Action::MasterStep(true)),
                ("Focus manually", Action::Focus(1)),
                ("Focus for one hour", Action::Focus(2)),
                ("Focus off", Action::Focus(0)),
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
        let action = self.items(context).get(self.selected)?.1;
        if !available(action, context) {
            return None;
        }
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
        if group == 6 && code == 15 {
            self.selected ^= 1;
            return None;
        }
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
                if let Some(action) = controls::click(context.width, x, y, context.music, context.audio) {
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
        if self.open == Some(6) {
            return Rect {
                x: (context.width - 560).max(0),
                y: 40,
                w: 560,
                h: 620,
            };
        }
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
        hovered_control: bool,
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
            if index == 0 {
                row.icon_round(Rect { x: header.x + 4, y: 4, w: 24, h: 24 }, 6, 0xe1e8f2, 255);
                super::launcher::icon_draw(row, App::Welcome, Rect { y: 1, h: 30, ..header });
                continue;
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
        if self.open == Some(7) || hovered_control {
            row.icon_round(
                Rect {
                    y: 4,
                    h: 24,
                    ..button
                },
                6,
                0xffffff,
                if self.open == Some(7) { 48 } else { 24 },
            );
        }
        for (y, knob) in [(8, 10), (18, 22)] {
            row.rounded_border(
                Rect { x: button.x + 6, y, w: 20, h: 7 },
                3,
                1,
                0xf2f5fb,
                255,
            );
            row.circle(button.x + knob, y + 3, 2, 0xf2f5fb);
        }
        if !state.focus.allows_alerts() {
            row.circle(button.x + 29, 5, 3, 0x9dbeff);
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
            let mut y = 52;
            let x = bounds.x + 14;
            let mut line = |text: &str| {
                row.text(x, y, text, 0xe5e6ef);
                y += 24;
            };
            line(if context.visible { context.app.title() } else { "Desktop" });
            line("Shortcut help: Tab changes page; Esc closes");
            if self.selected == 0 {
                line("Meta = guest Super / Windows key (no AltGr)");
                for (_, title, action) in SHORTCUTS {
                    if available(*action, context) {
                        line(title);
                    }
                }
                line("F4 / Meta+Space  Search applications");
                line("Meta+Left/Right  Switch Space");
                line("Meta+Shift+Left/Right  Move focused window");
                line("F1 Applications; F2 Menus; F7 GUI registry");
                line("F6 GUI focus / next; F11 built-in fullscreen");
                line("F10 exits desktop (unsent work can be lost)");
                line("Menus: arrows / Enter / Esc; all menu actions");
            } else {
                drop(line);
                for (index, app) in super::launcher::APPS.iter().take(10).enumerate() {
                    row.text(
                        x,
                        y,
                        [
                            "Meta+1", "Meta+2", "Meta+3", "Meta+4", "Meta+5", "Meta+6", "Meta+7",
                            "Meta+8", "Meta+9", "Meta+0",
                        ][index],
                        0xe5e6ef,
                    );
                    row.text(x + 90, y, app.title(), 0xe5e6ef);
                    y += 24;
                }
                row.text(x, y, "F4: search all applications by name", 0xe5e6ef);
                y += 24;
                if context.local || context.external {
                    for (_, title, action) in local_shortcuts(context.app) {
                        if available(*action, context) {
                            row.text(x, y, title, 0xe5e6ef);
                            y += 24;
                        }
                    }
                } else {
                    row.text(
                        x,
                        y,
                        "App commands unavailable in this input context",
                        0xe5e6ef,
                    );
                }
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
            for (index, (label, action)) in items.iter().enumerate() {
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
                row.text(bounds.x + 14, y + 3, label,
                    if available(*action, context) { 0xf2f2f5 } else { 0x7d8996 });
            }
        }
    }
}
