//! Bounded native application search and raw set-one shortcut ownership.
use crate::wm::{App, Rect, APPS};

#[derive(PartialEq, Debug)]
pub enum Shortcut {
    Pass,
    Consume,
    Modal,
    Search,
    Workspace { delta: i32, moving: bool },
    Command(u16),
}

#[derive(Default)]
pub struct Hotkeys {
    down: [u64; 8],
    owned: [u64; 8],
    modal: [u64; 8],
}
impl Hotkeys {
    pub fn pressed(&self, key: usize) -> bool {
        key < 512 && self.down[key / 64] & (1 << (key % 64)) != 0
    }
    pub fn reserve(&mut self, code: u64) {
        let key = (code & !128) as usize;
        if key < 512 && code & 128 == 0 {
            self.owned[key / 64] |= 1 << (key % 64);
            self.modal[key / 64] |= 1 << (key % 64);
        }
    }
    pub fn key(&mut self, code: u64) -> Shortcut {
        let key = (code & !128) as usize;
        if key >= 512 {
            return Shortcut::Consume;
        }
        let bit = 1 << (key % 64);
        let was_down = self.pressed(key);
        let owned = self.owned[key / 64] & bit != 0;
        let modal = self.modal[key / 64] & bit != 0;
        let released = code & 128 != 0;
        if released {
            self.down[key / 64] &= !bit;
            self.owned[key / 64] &= !bit;
            self.modal[key / 64] &= !bit;
        } else {
            self.down[key / 64] |= bit;
        }
        let meta = self.pressed(0x15b) || self.pressed(0x15c);
        let control = self.pressed(29) || self.pressed(0x11d);
        let alt = self.pressed(56) || self.pressed(0x138);
        let meta_command = meta && !control && !alt && !self.pressed(42) && !self.pressed(54);
        if !released
            && !was_down
            && ((control && self.pressed(56) && !self.pressed(0x138)) || (meta && !control && !alt))
            && matches!(key, 0x14b | 0x14d)
        {
            self.reserve(code);
            self.modal[key / 64] &= !bit;
            return Shortcut::Workspace {
                delta: if key == 0x14d { 1 } else { -1 },
                moving: self.pressed(42) || self.pressed(54),
            };
        }
        if !released
            && !was_down
            && ((key == 62 && !meta_command) || (key == 57 && meta && !control && !alt))
        {
            self.reserve(code);
            self.modal[key / 64] &= !bit;
            return Shortcut::Search;
        }
        if released && !owned && !matches!(key, 62 | 0x15b | 0x15c) {
            return Shortcut::Pass;
        }
        if !released && meta && !matches!(key, 0x15b | 0x15c) {
            if was_down && !owned {
                return Shortcut::Consume;
            }
            self.reserve(code);
            self.modal[key / 64] &= !bit;
            if !was_down && meta_command {
                return Shortcut::Command(key as u16);
            }
            return Shortcut::Consume;
        }
        if owned && modal && !released && !meta {
            return Shortcut::Modal;
        }
        if owned || key == 62 || matches!(key, 0x15b | 0x15c) || meta {
            Shortcut::Consume
        } else {
            Shortcut::Pass
        }
    }
}

pub struct Search {
    pub open: bool,
    pub selected: usize,
    pub count: usize,
    pub first: usize,
    pub full: bool,
    query: [u8; 64],
    len: usize,
    results: [usize; APPS.len()],
    width: i32,
    height: i32,
}
impl Search {
    pub fn new(width: i32, height: i32) -> Self {
        Self {
            open: false,
            selected: 0,
            count: APPS.len(),
            first: 0,
            full: false,
            query: [0; 64],
            len: 0,
            results: core::array::from_fn(|index| index),
            width,
            height,
        }
    }
    pub fn query(&self) -> &str {
        core::str::from_utf8(&self.query[..self.len]).expect("search input is ASCII")
    }
    pub fn toggle(&mut self) {
        self.open = !self.open;
        if self.open {
            self.len = 0;
            self.full = false;
            self.filter();
        }
    }
    fn filter(&mut self) {
        self.count = 0;
        for (index, app) in APPS.iter().enumerate() {
            let query = self.query().trim();
            if query.is_empty()
                || app
                    .title()
                    .as_bytes()
                    .windows(query.len())
                    .any(|part| part.eq_ignore_ascii_case(query.as_bytes()))
            {
                self.results[self.count] = index;
                self.count += 1;
            }
        }
        self.selected = 0;
        self.first = 0;
    }
    pub fn app(&self, index: usize) -> Option<App> {
        (index < self.count).then(|| APPS[self.results[index]])
    }
    pub fn bounds(&self) -> Rect {
        let w = 600.min(self.width - 32);
        Rect {
            x: (self.width - w) / 2,
            y: ((self.height - 376) / 3).max(40),
            w,
            h: 376,
        }
    }
    pub fn damage(&self) -> Rect {
        let r = self.bounds();
        Rect {
            x: r.x - 6,
            y: r.y - 6,
            w: r.w + 12,
            h: r.h + 20,
        }
    }
    pub fn item(&self, index: usize) -> Rect {
        let r = self.bounds();
        Rect {
            x: r.x + 12,
            y: r.y + 76 + (index - self.first) as i32 * 44,
            w: r.w - 24,
            h: 42,
        }
    }
    pub fn key(&mut self, code: u64, bytes: &[u8]) -> Option<App> {
        if !self.open || code & 128 != 0 {
            return None;
        }
        match code {
            1 => self.open = false,
            0x148 if self.count != 0 => self.selected = self.selected.saturating_sub(1),
            0x150 if self.count != 0 => self.selected = (self.selected + 1).min(self.count - 1),
            28 if self.count != 0 => {
                self.open = false;
                return self.app(self.selected);
            }
            14 => {
                self.len = self.len.saturating_sub(1);
                self.full = false;
                self.filter();
            }
            _ => {
                if bytes.iter().all(|byte| (32..=126).contains(byte)) {
                    for &byte in bytes {
                        if self.len == self.query.len() {
                            self.full = true;
                            break;
                        }
                        self.query[self.len] = byte;
                        self.len += 1;
                    }
                    if !bytes.is_empty() {
                        self.filter();
                    }
                }
            }
        }
        if self.selected < self.first {
            self.first = self.selected;
        }
        if self.selected >= self.first + 6 {
            self.first = self.selected - 5;
        }
        None
    }
    pub fn click(&mut self, x: i32, y: i32) -> Option<App> {
        if !self.open {
            return None;
        }
        if !self.bounds().contains(x, y) {
            self.open = false;
            return None;
        }
        for index in self.first..(self.first + 6).min(self.count) {
            if self.item(index).contains(x, y) {
                self.selected = index;
                self.open = false;
                return self.app(index);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn filter_edit_select_no_hit_and_capacity() {
        let mut s = Search::new(1280, 800);
        s.toggle();
        s.key(0, b"TeRm");
        assert_eq!(s.app(0), Some(App::Terminal));
        s.key(14, b"");
        assert_eq!(s.query(), "TeR");
        s.key(0, b"xyz");
        assert_eq!(s.count, 0);
        assert_eq!(s.key(28, b"\r"), None);
        assert!(s.open);
        s.key(1, b"");
        s.toggle();
        for _ in 0..7 {
            s.key(0x150, b"");
        }
        assert_eq!(s.first, 2);
        assert_eq!(s.key(28, b"\r"), Some(App::Terminal));
        s.toggle();
        s.key(0, &[b'x'; 65]);
        assert_eq!(s.query().len(), 64);
        assert!(s.full);
    }
    #[test]
    fn raw_meta_repeat_release_and_modal_ownership() {
        let mut k = Hotkeys::default();
        assert_eq!(k.key(29), Shortcut::Pass);
        assert_eq!(k.key(57), Shortcut::Pass);
        k.key(57 | 128);
        k.key(29 | 128);
        assert_eq!(k.key(0x15b), Shortcut::Consume);
        assert_eq!(k.key(57), Shortcut::Search);
        assert_eq!(k.key(57), Shortcut::Consume);
        k.key(0x15b | 128);
        assert_eq!(k.key(57), Shortcut::Consume);
        assert_eq!(k.key(57 | 128), Shortcut::Consume);
        assert_eq!(k.key(57), Shortcut::Pass);
        k.key(20);
        k.reserve(20);
        assert_eq!(k.key(20), Shortcut::Modal);
        assert_eq!(k.key(20 | 128), Shortcut::Consume);
        assert_eq!(k.key(20), Shortcut::Pass);
        assert_eq!(k.key(62), Shortcut::Search);
        assert_eq!(k.key(62), Shortcut::Consume);
    }
    #[test]
    fn mouse_hits_and_cancel() {
        let mut s = Search::new(1280, 800);
        s.toggle();
        let r = s.item(2);
        assert_eq!(s.click(r.x + 10, r.y + 10), Some(App::Browser));
        s.toggle();
        assert_eq!(s.click(0, 0), None);
        assert!(!s.open);
    }
    #[test]
    fn workspace_chord_has_real_modifiers_and_one_action_per_press() {
        let mut k = Hotkeys::default();
        k.key(29);
        k.key(56);
        k.key(42);
        assert_eq!(
            k.key(0x14d),
            Shortcut::Workspace {
                delta: 1,
                moving: true
            }
        );
        assert_eq!(k.key(0x14d), Shortcut::Consume);
        k.key(29 | 128);
        assert_eq!(k.key(0x14d), Shortcut::Consume);
        assert_eq!(k.key(0x14d | 128), Shortcut::Consume);
        assert_eq!(k.key(0x14d), Shortcut::Pass);
        k = Hotkeys::default();
        assert_eq!(k.key(0x14b), Shortcut::Pass);
    }
    #[test]
    fn desktop_commands_keep_press_repeat_and_release_ownership() {
        let mut k = Hotkeys::default();
        k.key(0x15b);
        assert_eq!(k.key(19), Shortcut::Command(19));
        assert_eq!(k.key(19), Shortcut::Consume);
        k.key(0x15b | 128);
        assert_eq!(k.key(19), Shortcut::Consume);
        assert_eq!(k.key(19 | 128), Shortcut::Consume);
        assert_eq!(k.key(19), Shortcut::Pass);
    }
    #[test]
    fn altgr_and_existing_modifier_releases_are_not_desktop_commands() {
        let mut k = Hotkeys::default();
        k.key(29);
        k.key(0x138);
        assert_eq!(k.key(0x14d), Shortcut::Pass);
        assert_eq!(k.key(19), Shortcut::Pass);
        k.key(42);
        k.key(0x15b);
        assert_eq!(k.key(42 | 128), Shortcut::Pass);
        assert_eq!(k.key(19 | 128), Shortcut::Pass);
        assert_eq!(k.key(19), Shortcut::Consume);
        assert_eq!(k.key(29 | 128), Shortcut::Pass);
        assert_eq!(k.key(0x138 | 128), Shortcut::Pass);
        k.key(19 | 128);
        assert_eq!(k.key(19), Shortcut::Command(19));
    }
}
