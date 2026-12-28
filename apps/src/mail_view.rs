//! Mail-only geometry and bounded draft/text presentation shared with native UI.
use crate::{desktop::Text, wm::Rect};
use core::fmt::Write;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Compose,
    Connect,
    Poll,
    Refresh,
    Disconnect,
    Provider(usize),
    Folder(usize),
    Message(usize),
    Field(usize),
    Back,
    Next,
    Send,
    Cancel,
}

pub struct Layout {
    pub sidebar: Rect,
    pub content: Rect,
    pub footer: Rect,
    pub compose: Rect,
    pub connect: Rect,
    pub poll: Rect,
    pub refresh: Rect,
    pub disconnect: Rect,
    pub providers: [Rect; 2],
    pub folders: [Rect; 8],
    pub fields: [Rect; 3],
    pub send: Rect,
    pub cancel: Rect,
    pub back: Rect,
    pub next: Rect,
    pub rows: usize,
}
impl Layout {
    pub fn new(r: Rect) -> Self {
        let sidebar = Rect {
            x: r.x + 1,
            y: r.y + 96,
            w: 174,
            h: r.h - 153,
        };
        let content = Rect {
            x: r.x + 192,
            y: r.y + 112,
            w: r.w - 212,
            h: r.h - 184,
        };
        let button = |x, y, w| Rect { x, y, w, h: 32 };
        Self {
            sidebar,
            content,
            footer: Rect {
                x: r.x + 1,
                y: r.y + r.h - 57,
                w: r.w - 2,
                h: 56,
            },
            compose: button(r.x + r.w - 140, r.y + 52, 120),
            refresh: button(r.x + r.w - 236, r.y + 52, 84),
            connect: button(r.x + 16, sidebar.y + sidebar.h - 84, 142),
            poll: button(r.x + 16, sidebar.y + sidebar.h - 44, 66),
            disconnect: button(r.x + 88, sidebar.y + sidebar.h - 44, 70),
            providers: [
                button(r.x + 16, sidebar.y + 36, 142),
                button(r.x + 16, sidebar.y + 76, 142),
            ],
            folders: core::array::from_fn(|i| {
                button(r.x + 12, sidebar.y + 158 + i as i32 * 32, 150)
            }),
            fields: [
                Rect {
                    x: content.x,
                    y: content.y + 52,
                    w: content.w,
                    h: 42,
                },
                Rect {
                    x: content.x,
                    y: content.y + 100,
                    w: content.w,
                    h: 42,
                },
                Rect {
                    x: content.x,
                    y: content.y + 150,
                    w: content.w,
                    h: (content.h - 206).max(42),
                },
            ],
            send: button(content.x, content.y + content.h - 40, 136),
            cancel: button(content.x + 148, content.y + content.h - 40, 100),
            back: button(content.x + content.w - 92, content.y, 92),
            next: button(content.x + content.w - 92, content.y + content.h - 36, 92),
            rows: ((content.h - 96).max(76) / 76).min(4) as usize,
        }
    }
    pub fn message(&self, index: usize) -> Rect {
        Rect {
            x: self.content.x,
            y: self.content.y + 52 + index as i32 * 76,
            w: self.content.w,
            h: 72,
        }
    }
    pub fn action(&self, x: i32, y: i32, compose: bool, reading: bool) -> Option<Action> {
        if self.compose.contains(x, y) {
            return Some(Action::Compose);
        }
        if compose {
            for (r, action) in [(self.send, Action::Send), (self.cancel, Action::Cancel)] {
                if r.contains(x, y) {
                    return Some(action);
                }
            }
            for (i, r) in self.fields.iter().enumerate() {
                if r.contains(x, y) {
                    return Some(Action::Field(i));
                }
            }
            return None;
        }
        for (r, action) in [
            (self.connect, Action::Connect),
            (self.poll, Action::Poll),
            (self.refresh, Action::Refresh),
            (self.disconnect, Action::Disconnect),
        ] {
            if r.contains(x, y) {
                return Some(action);
            }
        }
        for (i, r) in self.providers.iter().enumerate() {
            if r.contains(x, y) {
                return Some(Action::Provider(i));
            }
        }
        for (i, r) in self.folders.iter().enumerate() {
            // Folder rows must not steal clicks from account controls in short windows.
            if r.y + r.h <= self.connect.y - 12 && r.contains(x, y) {
                return Some(Action::Folder(i));
            }
        }
        if reading {
            return self.back.contains(x, y).then_some(Action::Back);
        }
        if self.next.contains(x, y) {
            return Some(Action::Next);
        }
        (0..self.rows)
            .find(|i| self.message(*i).contains(x, y))
            .map(Action::Message)
    }
}

#[derive(Default)]
pub struct Draft {
    pub fields: [Text<1024>; 3],
    pub field: usize,
    pub confirming: bool,
    pub scroll: usize,
}
#[derive(Debug, PartialEq, Eq)]
pub enum Edit {
    Changed,
    Close,
    ConfirmSend,
    Full,
    Ignored,
}
impl Draft {
    pub fn key(&mut self, key: u64, bytes: &[u8]) -> Edit {
        if key == 1 {
            if self.confirming {
                self.confirming = false;
                return Edit::Changed;
            }
            return Edit::Close;
        }
        if self.confirming && bytes == b"\r" {
            return Edit::ConfirmSend;
        }
        if bytes == b"\t" {
            self.field = (self.field + 1) % 3;
            self.confirming = false;
            return Edit::Changed;
        }
        if bytes == b"\r" {
            self.confirming = false;
            if self.field < 2 {
                self.field += 1;
                return Edit::Changed;
            }
            return if self.fields[2].write_str("\n").is_ok() {
                Edit::Changed
            } else {
                Edit::Full
            };
        }
        if bytes == b"\x08" || bytes == b"\x7f" {
            self.fields[self.field].pop();
            self.confirming = false;
            return Edit::Changed;
        }
        if !bytes.is_empty() && bytes.iter().all(|b| (32..127).contains(b)) {
            if self.fields[self.field].as_str().len() + bytes.len() > 1024 {
                return Edit::Full;
            }
            for byte in bytes {
                self.fields[self.field].push(*byte);
            }
            self.confirming = false;
            return Edit::Changed;
        }
        Edit::Ignored
    }
}

pub fn visible_start(selected: usize, start: usize, rows: usize) -> usize {
    if selected < start {
        selected
    } else if selected >= start + rows.max(1) {
        selected + 1 - rows.max(1)
    } else {
        start
    }
}

pub fn label(value: &str, width: usize) -> Text<120> {
    let width = width.clamp(3, 120);
    let mut result = Text::default();
    let count = value.chars().count();
    for ch in value
        .chars()
        .take(if count > width { width - 3 } else { width })
    {
        result.push(if ch.is_ascii() && !ch.is_ascii_control() {
            ch as u8
        } else {
            b'?'
        });
    }
    if count > width {
        result.write_str("...").expect("bounded label");
    }
    result
}

pub struct Lines<'a> {
    remaining: Option<&'a str>,
    width: usize,
}
impl<'a> Lines<'a> {
    pub fn new(text: &'a str, width: usize) -> Self {
        Self {
            remaining: (!text.is_empty()).then_some(text),
            width: width.clamp(1, 120),
        }
    }
}
impl Iterator for Lines<'_> {
    type Item = Text<120>;
    fn next(&mut self) -> Option<Self::Item> {
        let text = self.remaining?;
        let mut end = text.len();
        let mut next = None;
        let mut space = None;
        for (count, (i, ch)) in text.char_indices().enumerate() {
            if ch == '\n' {
                end = i;
                next = Some(&text[i + 1..]);
                break;
            }
            if count == self.width {
                end = space.filter(|i| *i > 0).unwrap_or(i);
                next = Some(if end == i {
                    &text[i..]
                } else {
                    &text[end + 1..]
                });
                break;
            }
            if ch == ' ' {
                space = Some(i);
            }
        }
        self.remaining = next;
        let mut result = Text::default();
        for ch in text[..end].chars().filter(|ch| *ch != '\r') {
            result.push(if ch == '\t' {
                b' '
            } else if ch.is_ascii() && !ch.is_ascii_control() {
                ch as u8
            } else {
                b'?'
            });
        }
        Some(result)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::borrow::ToOwned;
    #[test]
    fn drawn_controls_and_hit_regions_agree_without_gap_actions() {
        for (w, h) in [(840, 600), (1248, 664)] {
            let l = Layout::new(Rect {
                x: 100,
                y: 96,
                w,
                h,
            });
            assert_eq!(
                l.action(l.compose.x + 8, l.compose.y + 8, false, false),
                Some(Action::Compose)
            );
            assert_eq!(
                l.action(l.send.x + 8, l.send.y + 8, true, false),
                Some(Action::Send)
            );
            assert_eq!(
                l.action(l.fields[2].x + 8, l.fields[2].y + 8, true, false),
                Some(Action::Field(2))
            );
            assert_eq!(
                l.action(l.send.x + l.send.w + 4, l.send.y + 8, true, false),
                None
            );
            assert_eq!(
                l.action(l.message(0).x + 8, l.message(0).y + 73, false, false),
                None
            );
            assert_eq!(
                l.action(l.sidebar.x - 8, l.providers[0].y + 8, false, false),
                None
            );
            assert_eq!(
                l.action(l.providers[0].x + 8, l.providers[0].y + 8, true, false),
                None
            );
        }
    }
    #[test]
    fn multiline_draft_preserves_text_and_requires_explicit_confirmation() {
        let mut draft = Draft::default();
        draft.key(0, b"a@example.test");
        draft.key(0, b"\r");
        draft.key(0, b"Subject");
        draft.key(0, b"\r");
        draft.key(0, b"First line");
        assert_eq!(draft.key(0, b"\r"), Edit::Changed);
        draft.key(0, b"Second line");
        assert_eq!(draft.fields[2].as_str(), "First line\nSecond line");
        draft.confirming = true;
        assert_eq!(draft.key(1, b""), Edit::Changed);
        assert!(!draft.confirming);
        assert_eq!(draft.key(1, b""), Edit::Close);
        assert_eq!(draft.fields[2].as_str(), "First line\nSecond line");
        draft.confirming = true;
        assert_eq!(draft.key(0, b"\r"), Edit::ConfirmSend);
        draft.key(0, b"x");
        assert!(!draft.confirming);
    }
    #[test]
    fn draft_capacity_is_atomic_and_scrolling_keeps_selection_visible() {
        let mut draft = Draft::default();
        draft.fields[0].set(&"a".repeat(1023)).unwrap();
        assert_eq!(draft.key(0, b"xy"), Edit::Full);
        assert_eq!(draft.fields[0].as_str().len(), 1023);
        assert_eq!(visible_start(7, 0, 4), 4);
        assert_eq!(visible_start(2, 4, 4), 2);
    }
    #[test]
    fn wrapping_preserves_line_breaks_and_never_splits_utf8_bytes() {
        let lines: std::vec::Vec<_> = Lines::new("Hello world\n\nOl\u{e1}\n", 8)
            .map(|line| line.as_str().to_owned())
            .collect();
        assert_eq!(lines, ["Hello", "world", "", "Ol?", ""]);
        let lines: std::vec::Vec<_> = Lines::new("abcdefghij", 4)
            .map(|line| line.as_str().to_owned())
            .collect();
        assert_eq!(lines, ["abcd", "efgh", "ij"]);
        assert_eq!(label("Ol\u{e1} world", 6).as_str(), "Ol?...");
    }
}
