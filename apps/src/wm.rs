//! Small native window model; coordinates are signed to make edge drags safe.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum App {
    Settings,
    Files,
    Welcome,
    Browser,
    Terminal,
    Mail,
    Mines,
    Tetris,
    Video,
    Music,
    Arcade,
    Notes,
    Calendar,
    Activity,
    Photos,
    Store,
    Calculator,
    Office,
    Messages,
    TextEditor,
    DiskUtility,
    AppMonitor,
    Preview,
    Whiteboard,
    VoiceMemos,
    Weather,
    PhotoBooth,
}
pub const APPS: [App; 26] = [
    App::Files,
    App::Settings,
    App::Browser,
    App::Video,
    App::Mines,
    App::Tetris,
    App::Mail,
    App::Terminal,
    App::Music,
    App::Arcade,
    App::Notes,
    App::Calendar,
    App::Activity,
    App::Photos,
    App::Store,
    App::Calculator,
    App::Office,
    App::Messages,
    App::TextEditor,
    App::DiskUtility,
    App::AppMonitor,
    App::Preview,
    App::Whiteboard,
    App::VoiceMemos,
    App::Weather,
    App::PhotoBooth,
];
pub const WINDOWS: usize = APPS.len() + 1;
impl App {
    pub const fn window_id(self) -> usize {
        self as usize
    }
    pub fn title(self) -> &'static str {
        match self {
            Self::Settings => "Settings",
            Self::Files => "Files",
            Self::Welcome => "Welcome",
            Self::Browser => "Browser",
            Self::Terminal => "Terminal",
            Self::Mail => "Mail",
            Self::Mines => "Minesweeper",
            Self::Tetris => "Tetris",
            Self::Video => "Video",
            Self::Music => "Music",
            Self::Arcade => "Arcade",
            Self::Notes => "Notes",
            Self::Calendar => "Calendar",
            Self::Activity => "Activity Monitor",
            Self::Photos => "Photos",
            Self::Store => "App Store",
            Self::Calculator => "Calculator",
            Self::Office => "Office",
            Self::Messages => "Messages",
            Self::TextEditor => "Text Editor",
            Self::DiskUtility => "Disk Utility",
            Self::AppMonitor => "App Monitor",
            Self::Preview => "Preview",
            Self::Whiteboard => "Whiteboard",
            Self::VoiceMemos => "Voice Memos",
            Self::Weather => "Weather",
            Self::PhotoBooth => "Photo Booth",
        }
    }
}

impl Rect {
    pub fn contains(self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
    pub fn union(self, b: Self) -> Self {
        let x = self.x.min(b.x);
        let y = self.y.min(b.y);
        Self {
            x,
            y,
            w: (self.x + self.w).max(b.x + b.w) - x,
            h: (self.y + self.h).max(b.y + b.h) - y,
        }
    }
}

pub struct Desktop {
    pub apps: [App; WINDOWS],
    pub windows: [Rect; WINDOWS],
    pub order: [usize; WINDOWS],
    pub x: i32,
    pub y: i32,
    pub buttons: u64,
    pub drag: Option<usize>,
    pub hidden: [bool; WINDOWS],
    pub opened: [bool; WINDOWS],
    pub fullscreen: Option<usize>,
    pub workspace: u8,
    pub spaces: [u8; WINDOWS],
    space_orders: [[usize; WINDOWS]; 4],
    fullscreen_restore: Option<Rect>,
    restored: [Option<Rect>; WINDOWS],
    width: i32,
    height: i32,
}

impl Desktop {
    pub fn new(width: i32, height: i32) -> Self {
        let mut apps = [App::Welcome; WINDOWS];
        for app in APPS {
            apps[app.window_id()] = app;
        }
        let mut windows = [Rect {
            x: 0,
            y: 0,
            w: 0,
            h: 0,
        }; WINDOWS];
        windows[..3].copy_from_slice(&[
            Rect {
                x: 30,
                y: 64,
                w: 360,
                h: 216,
            },
            Rect {
                x: width - 380,
                y: 128,
                w: 350,
                h: 240,
            },
            Rect {
                x: 80,
                y: height - 340,
                w: 480,
                h: 240,
            },
        ]);
        let order = core::array::from_fn(|index| (index + 3) % WINDOWS);
        let hidden = core::array::from_fn(|index| index >= 3);
        Self {
            apps,
            windows,
            order,
            x: width / 2,
            y: height / 2,
            buttons: 0,
            drag: None,
            hidden,
            opened: core::array::from_fn(|index| index < 3),
            fullscreen: None,
            workspace: 0,
            spaces: [0; WINDOWS],
            space_orders: [order; 4],
            fullscreen_restore: None,
            restored: [None; WINDOWS],
            width,
            height,
        }
    }
    pub fn focused(&self) -> usize {
        self.order[WINDOWS - 1]
    }
    pub fn active(&self) -> Option<usize> {
        self.order
            .iter()
            .rev()
            .copied()
            .find(|id| self.visible(*id))
    }
    pub fn visible_app(&self, app: App) -> bool {
        self.visible(app.window_id())
    }
    pub fn hit(&self, x: i32, y: i32) -> Option<usize> {
        self.order
            .iter()
            .rev()
            .copied()
            .find(|id| self.visible(*id) && self.windows[*id].contains(x, y))
    }
    pub fn focus(&mut self, id: usize) {
        if !self.opened[id] {
            return;
        }
        if self.spaces[id] != self.workspace {
            self.switch_workspace(self.spaces[id]);
        }
        if self.fullscreen.is_some_and(|current| current != id) {
            self.leave_fullscreen();
        }
        self.hidden[id] = false;
        let position = self.order.iter().position(|v| *v == id).unwrap();
        self.order[position..].rotate_left(1);
    }
    pub fn open_app(&mut self, id: usize, app: App) {
        assert_eq!(id, app.window_id());
        if !self.opened[id] || app == App::Settings {
            self.spaces[id] = self.workspace;
        }
        self.apps[id] = app;
        self.opened[id] = true;
        self.focus(id);
    }
    pub fn close(&mut self, id: usize) {
        self.minimize(id);
        self.opened[id] = false;
    }
    pub fn move_window(&mut self, id: usize, dx: i32, dy: i32) {
        if self.fullscreen == Some(id) {
            return;
        }
        let r = &mut self.windows[id];
        r.x = (r.x + dx).clamp(0, self.width - r.w);
        r.y = (r.y + dy).clamp(40, (self.height - r.h - 88).max(40));
    }
    pub fn minimize(&mut self, id: usize) {
        if self.fullscreen == Some(id) {
            self.leave_fullscreen();
        }
        self.hidden[id] = true;
        if self.drag == Some(id) {
            self.drag = None;
        }
        if let Some(next) = self.order.iter().rev().copied().find(|i| self.visible(*i)) {
            self.focus(next);
        }
    }
    pub fn zoom(&mut self, id: usize) {
        self.leave_fullscreen();
        self.windows[id] = if let Some(r) = self.restored[id].take() {
            r
        } else {
            self.restored[id] = Some(self.windows[id]);
            Rect {
                x: 16,
                y: 48,
                w: self.width - 32,
                h: self.height - 144,
            }
        };
        self.drag = None;
    }
    fn leave_fullscreen(&mut self) {
        if let Some(id) = self.fullscreen.take() {
            self.windows[id] = self.fullscreen_restore.take().expect("fullscreen restore");
        }
    }
    pub fn toggle_fullscreen(&mut self) {
        if self.active().is_none() {
            return;
        }
        if self.fullscreen.is_some() {
            self.leave_fullscreen();
        } else {
            let id = self.focused();
            self.hidden[id] = false;
            self.fullscreen_restore = Some(self.windows[id]);
            self.windows[id] = Rect {
                x: 0,
                y: 0,
                w: self.width,
                h: self.height,
            };
            self.fullscreen = Some(id);
        }
        self.drag = None;
    }
    pub fn pointer(&mut self, dx: i64, dy: i64, buttons: u64) {
        let old_x = self.x;
        let old_y = self.y;
        self.x =
            (i64::from(self.x) + dx.clamp(-256, 256)).clamp(0, i64::from(self.width - 1)) as i32;
        self.y =
            (i64::from(self.y) + dy.clamp(-256, 256)).clamp(0, i64::from(self.height - 1)) as i32;
        if buttons & 1 != 0 && self.buttons & 1 == 0 {
            self.drag = None;
            if let Some(id) = self.hit(self.x, self.y) {
                self.focus(id);
                if self.fullscreen.is_none()
                    && self.y < self.windows[id].y + 40
                    && self.x >= self.windows[id].x + 84
                {
                    self.drag = Some(id);
                }
            }
        } else if buttons & 1 != 0 {
            if let Some(id) = self.drag {
                self.move_window(id, self.x - old_x, self.y - old_y);
            }
        }
        if buttons & 1 == 0 {
            self.drag = None;
        }
        self.buttons = buttons;
    }
    pub fn cursor(&self) -> Rect {
        Rect {
            x: self.x,
            y: self.y,
            w: 18,
            h: 28,
        }
    }
    pub fn visible(&self, id: usize) -> bool {
        self.opened[id] && !self.hidden[id] && self.spaces[id] == self.workspace
    }
    pub fn switch_workspace(&mut self, target: u8) {
        assert!(target < 4);
        if target == self.workspace {
            return;
        }
        self.leave_fullscreen();
        self.drag = None;
        self.space_orders[self.workspace as usize] = self.order;
        self.workspace = target;
        self.order = self.space_orders[target as usize];
        if let Some(id) = self
            .order
            .iter()
            .rev()
            .copied()
            .find(|id| self.visible(*id))
        {
            self.focus(id);
        }
    }
    pub fn move_to_workspace(&mut self, id: usize, target: u8) {
        assert!(target < 4);
        if !self.visible(id) || self.spaces[id] == target {
            return;
        }
        self.leave_fullscreen();
        self.drag = None;
        self.spaces[id] = target;
        if let Some(next) = self
            .order
            .iter()
            .rev()
            .copied()
            .find(|id| self.visible(*id))
        {
            self.focus(next);
        }
    }
    pub fn next_window(&mut self) {
        if let Some(id) = self.order.iter().copied().find(|id| self.visible(*id)) {
            self.focus(id);
        }
    }
}

// Original 5x7 bitmap glyphs, authored here; no acquired font resources.
pub fn glyph(c: u8) -> [u8; 7] {
    match c {
        b'a' => [0, 0, 14, 1, 15, 17, 15],
        b'b' => [16, 16, 30, 17, 17, 17, 30],
        b'c' => [0, 0, 14, 17, 16, 17, 14],
        b'd' => [1, 1, 15, 17, 17, 17, 15],
        b'e' => [0, 0, 14, 17, 31, 16, 14],
        b'f' => [6, 8, 8, 28, 8, 8, 8],
        b'g' => [0, 15, 17, 17, 15, 1, 14],
        b'h' => [16, 16, 30, 17, 17, 17, 17],
        b'i' => [4, 0, 12, 4, 4, 4, 14],
        b'j' => [2, 0, 6, 2, 2, 18, 12],
        b'k' => [16, 16, 18, 20, 24, 20, 18],
        b'l' => [12, 4, 4, 4, 4, 4, 14],
        b'm' => [0, 0, 26, 21, 21, 17, 17],
        b'n' => [0, 0, 30, 17, 17, 17, 17],
        b'o' => [0, 0, 14, 17, 17, 17, 14],
        b'p' => [0, 30, 17, 17, 30, 16, 16],
        b'q' => [0, 15, 17, 17, 15, 1, 1],
        b'r' => [0, 0, 22, 25, 16, 16, 16],
        b's' => [0, 0, 15, 16, 14, 1, 30],
        b't' => [8, 8, 28, 8, 8, 9, 6],
        b'u' => [0, 0, 17, 17, 17, 19, 13],
        b'v' => [0, 0, 17, 17, 17, 10, 4],
        b'w' => [0, 0, 17, 17, 21, 21, 10],
        b'x' => [0, 0, 17, 10, 4, 10, 17],
        b'y' => [0, 17, 17, 17, 15, 1, 14],
        b'z' => [0, 0, 31, 2, 4, 8, 31],
        b'A' => [14, 17, 17, 31, 17, 17, 17],
        b'B' => [30, 17, 17, 30, 17, 17, 30],
        b'C' => [14, 17, 16, 16, 16, 17, 14],
        b'D' => [30, 17, 17, 17, 17, 17, 30],
        b'E' => [31, 16, 16, 30, 16, 16, 31],
        b'F' => [31, 16, 16, 30, 16, 16, 16],
        b'G' => [14, 17, 16, 23, 17, 17, 15],
        b'H' => [17, 17, 17, 31, 17, 17, 17],
        b'I' => [14, 4, 4, 4, 4, 4, 14],
        b'J' => [7, 2, 2, 2, 18, 18, 12],
        b'K' => [17, 18, 20, 24, 20, 18, 17],
        b'L' => [16, 16, 16, 16, 16, 16, 31],
        b'M' => [17, 27, 21, 21, 17, 17, 17],
        b'N' => [17, 25, 21, 19, 17, 17, 17],
        b'O' => [14, 17, 17, 17, 17, 17, 14],
        b'P' => [30, 17, 17, 30, 16, 16, 16],
        b'Q' => [14, 17, 17, 17, 21, 18, 13],
        b'R' => [30, 17, 17, 30, 20, 18, 17],
        b'S' => [15, 16, 16, 14, 1, 1, 30],
        b'T' => [31, 4, 4, 4, 4, 4, 4],
        b'U' => [17, 17, 17, 17, 17, 17, 14],
        b'V' => [17, 17, 17, 17, 17, 10, 4],
        b'W' => [17, 17, 17, 21, 21, 21, 10],
        b'X' => [17, 17, 10, 4, 10, 17, 17],
        b'Y' => [17, 17, 10, 4, 4, 4, 4],
        b'Z' => [31, 1, 2, 4, 8, 16, 31],
        b'0' => [14, 17, 19, 21, 25, 17, 14],
        b'1' => [4, 12, 4, 4, 4, 4, 14],
        b'2' => [14, 17, 1, 2, 4, 8, 31],
        b'3' => [30, 1, 1, 14, 1, 1, 30],
        b'4' => [2, 6, 10, 18, 31, 2, 2],
        b'5' => [31, 16, 16, 30, 1, 1, 30],
        b'6' => [14, 16, 16, 30, 17, 17, 14],
        b'7' => [31, 1, 2, 4, 8, 8, 8],
        b'8' => [14, 17, 17, 14, 17, 17, 14],
        b'9' => [14, 17, 17, 15, 1, 1, 14],
        b'.' => [0, 0, 0, 0, 0, 6, 6],
        b':' => [0, 6, 6, 0, 6, 6, 0],
        b'/' => [1, 1, 2, 4, 8, 16, 16],
        b'-' => [0, 0, 0, 31, 0, 0, 0],
        b'_' => [0, 0, 0, 0, 0, 0, 31],
        b'=' => [0, 31, 0, 31, 0, 0, 0],
        b'(' => [2, 4, 8, 8, 8, 4, 2],
        b')' => [8, 4, 2, 2, 2, 4, 8],
        b'+' => [0, 4, 4, 31, 4, 4, 0],
        b'!' => [4, 4, 4, 4, 4, 0, 4],
        b'"' => [10, 10, 10, 0, 0, 0, 0],
        b'#' => [10, 31, 10, 10, 31, 10, 0],
        b'$' => [4, 15, 20, 14, 5, 30, 4],
        b'%' => [25, 25, 2, 4, 8, 19, 19],
        b'&' => [12, 18, 20, 8, 21, 18, 13],
        b'\'' => [4, 4, 8, 0, 0, 0, 0],
        b'*' => [0, 21, 14, 31, 14, 21, 0],
        b',' => [0, 0, 0, 0, 0, 4, 8],
        b';' => [0, 4, 0, 0, 4, 4, 8],
        b'<' => [1, 2, 4, 8, 4, 2, 1],
        b'>' => [16, 8, 4, 2, 4, 8, 16],
        b'?' => [14, 17, 1, 2, 4, 0, 4],
        b'@' => [14, 17, 23, 21, 23, 16, 14],
        b'[' => [14, 8, 8, 8, 8, 8, 14],
        b'\\' => [16, 16, 8, 4, 2, 1, 1],
        b']' => [14, 2, 2, 2, 2, 2, 14],
        b'^' => [4, 10, 17, 0, 0, 0, 0],
        b'`' => [8, 4, 2, 0, 0, 0, 0],
        b'{' => [3, 4, 4, 8, 4, 4, 3],
        b'|' => [4, 4, 4, 4, 4, 4, 4],
        b'}' => [24, 4, 4, 2, 4, 4, 24],
        b'~' => [0, 0, 9, 22, 0, 0, 0],
        b' ' => [0; 7],
        _ => [14, 17, 1, 2, 4, 0, 4],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn independent_apps_share_the_same_body_hit_test_and_stack() {
        let mut d = Desktop::new(1280, 800);
        d.windows[0] = Rect {
            x: 30,
            y: 64,
            w: 720,
            h: 490,
        };
        for app in [App::Browser, App::Terminal, App::Office, App::TextEditor] {
            let id = app.window_id();
            d.windows[id] = Rect {
                x: 160,
                y: 60,
                w: 802,
                h: 641,
            };
            d.open_app(id, app);
        }
        let editor = App::TextEditor.window_id();
        let office = App::Office.window_id();
        assert_eq!(d.hit(350, 300), Some(editor));
        d.x = 100;
        d.y = 200;
        d.pointer(0, 0, 1);
        assert_eq!(d.active(), Some(0));
        assert_eq!(d.hit(350, 300), Some(0));
        assert_eq!(d.drag, None);
        d.focus(office);
        assert_eq!(d.hit(350, 300), Some(office));
        d.windows[office].x = 220;
        assert_eq!(d.windows[editor].x, 160);
        assert!(d.visible_app(App::Browser) && d.visible_app(App::Terminal));
    }

    #[test]
    fn workspace_roundtrip_retains_each_app_geometry_order_focus_and_visibility() {
        let mut d = Desktop::new(1280, 800);
        let office = App::Office.window_id();
        let terminal = App::Terminal.window_id();
        d.windows[office] = Rect {
            x: 160,
            y: 60,
            w: 982,
            h: 681,
        };
        d.open_app(office, App::Office);
        d.windows[terminal] = Rect {
            x: 144,
            y: 124,
            w: 832,
            h: 548,
        };
        d.open_app(terminal, App::Terminal);
        let windows = d.windows;
        let order = d.order;
        d.switch_workspace(1);
        assert_eq!(d.active(), None);
        assert_eq!(d.hit(350, 300), None);
        d.open_app(App::Calculator.window_id(), App::Calculator);
        d.switch_workspace(0);
        assert_eq!(d.order, order);
        assert_eq!(d.active(), Some(terminal));
        assert_eq!(d.windows, windows);
        assert!(d.visible(office) && !d.visible_app(App::Calculator));
        d.minimize(office);
        d.switch_workspace(1);
        d.switch_workspace(0);
        assert!(!d.visible(office));
        d.focus(office);
        assert_eq!(d.active(), Some(office));
        assert_eq!(d.windows[terminal], windows[terminal]);
    }

    #[test]
    fn retiring_a_background_client_preserves_another_windows_fullscreen_and_drag() {
        let mut d = Desktop::new(1280, 800);
        let office = App::Office.window_id();
        let video = App::Video.window_id();
        d.open_app(office, App::Office);
        d.open_app(video, App::Video);
        d.toggle_fullscreen();
        let window = d.windows[video];
        d.close(office);
        assert_eq!(d.fullscreen, Some(video));
        assert_eq!(d.active(), Some(video));
        assert_eq!(d.windows[video], window);
        d.toggle_fullscreen();
        d.open_app(office, App::Office);
        d.focus(video);
        d.drag = Some(video);
        d.close(office);
        assert_eq!(d.drag, Some(video));
        assert!(!d.opened[office]);
    }

    #[test]
    fn opening_settings_edits_the_current_workspace_without_moving_other_apps() {
        let mut d = Desktop::new(1280, 800);
        let settings = App::Settings.window_id();
        let files = App::Files.window_id();
        for workspace in 0..4 {
            d.switch_workspace(workspace);
            d.open_app(settings, App::Settings);
            assert_eq!(d.workspace, workspace);
            assert_eq!(d.spaces[settings], workspace);
            assert!(d.visible_app(App::Settings));
            assert_eq!(d.focused(), settings);
            assert_eq!(d.spaces[files], 0);
        }
        d.open_app(files, App::Files);
        assert_eq!(d.workspace, 0);
        assert_eq!(d.spaces[settings], 3);
    }

    #[test]
    fn workspace_visibility_focus_and_preserved_geometry() {
        let mut d = Desktop::new(1280, 800);
        let windows = d.windows;
        d.move_to_workspace(2, 1);
        assert!(!d.visible(2));
        d.focus(0);
        d.switch_workspace(1);
        assert_eq!(d.focused(), 2);
        assert!(d.visible(2));
        d.switch_workspace(0);
        assert_eq!(d.focused(), 0);
        assert_eq!(d.windows, windows);
        d.switch_workspace(3);
        assert!((0..3).all(|id| !d.visible(id)));
        let order = d.order;
        d.x = windows[0].x + 20;
        d.y = windows[0].y + 80;
        d.pointer(0, 0, 1);
        assert_eq!(d.order, order);
        assert_eq!(d.drag, None);
        d.focus(2);
        assert_eq!(d.workspace, 1);
    }
    #[test]
    fn workspace_move_cancels_drag_and_restores_fullscreen() {
        let mut d = Desktop::new(1280, 800);
        let original = d.windows[2];
        d.toggle_fullscreen();
        d.drag = Some(2);
        d.move_to_workspace(2, 2);
        assert_eq!(d.fullscreen, None);
        assert_eq!(d.windows[2], original);
        assert_eq!(d.drag, None);
        assert_eq!(d.workspace, 0);
        d.switch_workspace(2);
        assert!(d.visible(2));
        d.minimize(2);
        d.switch_workspace(0);
        d.switch_workspace(2);
        assert!(!d.visible(2));
    }
    #[test]
    fn hit_focus_and_drag() {
        let mut d = Desktop::new(800, 600);
        d.x = 130;
        d.y = 75;
        d.pointer(0, 0, 1);
        assert_eq!(&d.order[WINDOWS - 3..], &[1, 2, 0]);
        assert_eq!(d.drag, Some(0));
        d.pointer(90, 50, 1);
        assert_eq!((d.windows[0].x, d.windows[0].y), (120, 114));
        d.pointer(0, 0, 0);
        d.pointer(20, 20, 0);
        assert_eq!((d.windows[0].x, d.windows[0].y), (120, 114));
        assert_eq!(d.drag, None);
    }
    #[test]
    fn client_click_does_not_drag_and_edges_are_bounded() {
        let mut d = Desktop::new(640, 480);
        d.x = 40;
        d.y = 110;
        d.pointer(0, 0, 1);
        assert_eq!(d.focused(), 0);
        assert_eq!(d.drag, None);
        d.move_window(0, -10000, 10000);
        assert_eq!((d.windows[0].x, d.windows[0].y), (0, 176));
        d.pointer(i64::MAX, i64::MIN, 0);
        assert!(d.x < 640 && d.y >= 0 && d.y < 480);
    }
    #[test]
    fn controls_minimize_restore_zoom_and_do_not_drag() {
        let mut d = Desktop::new(1280, 800);
        d.x = 48;
        d.y = 82;
        d.pointer(0, 0, 1);
        assert_eq!(d.drag, None);
        d.minimize(0);
        assert!(d.hidden[0]);
        d.focus(0);
        assert!(!d.hidden[0]);
        let old = d.windows[0];
        d.zoom(0);
        assert_eq!(d.windows[0].w, 1248);
        d.zoom(0);
        assert_eq!(d.windows[0], old);
        d.toggle_fullscreen();
        d.move_window(0, 12, 12);
        assert_eq!(
            d.windows[0],
            Rect {
                x: 0,
                y: 0,
                w: 1280,
                h: 800
            }
        );
        d.toggle_fullscreen();
        assert_eq!(d.windows[0], old);
    }
}
