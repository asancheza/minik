use super::{os, Rect, Row};
use core::{fmt::Write, ptr::addr_of_mut};
use minik_apps::{
    desktop::{valid_path, Text},
    office_storage,
    whiteboard::{Point, FILE_BYTES},
    whiteboard_client::{self as ui, Client, Paint, TOOLS},
};

struct State {
    client: Client,
    record: [u8; FILE_BYTES],
    scratch: [u8; FILE_BYTES],
    path: Text<127>,
    entry: Text<127>,
    expected: Option<u64>,
    dialog: u8,
    confirming: u8,
    replace_entry: bool,
    nonce: u32,
}
pub struct Whiteboard(&'static mut State);
impl Drop for Whiteboard {
    fn drop(&mut self) {
        if let Err(e) = os::memory::unmap(
            self.0 as *mut State as u64,
            core::mem::size_of::<State>().div_ceil(os::PAGE_SIZE),
        ) {
            os::eprintln!("whiteboard: cleanup failed {}", e);
        }
    }
}
impl Whiteboard {
    pub fn new() -> os::Result<Self> {
        let pointer = os::memory::reserve(
            core::mem::size_of::<State>().div_ceil(os::PAGE_SIZE),
            os::VM_READ | os::VM_WRITE,
        )? as *mut State;
        unsafe {
            Client::init_at(addr_of_mut!((*pointer).client));
            addr_of_mut!((*pointer).record).write_bytes(0, 1);
            addr_of_mut!((*pointer).scratch).write_bytes(0, 1);
            addr_of_mut!((*pointer).path).write(Text::default());
            addr_of_mut!((*pointer).entry).write(Text::default());
            addr_of_mut!((*pointer).expected).write(None);
            addr_of_mut!((*pointer).dialog).write(0);
            addr_of_mut!((*pointer).confirming).write(0);
            addr_of_mut!((*pointer).replace_entry).write(false);
            addr_of_mut!((*pointer).nonce).write(0);
            Ok(Self(&mut *pointer))
        }
    }
    pub fn modal(&self) -> bool {
        self.0.dialog != 0
    }
    pub fn cancel_pointer(&mut self) {
        self.0.client.cancel();
    }
    pub fn close(&mut self) -> bool {
        self.0.client.cancel();
        if self.0.client.board.dirty {
            self.0.dialog = 0;
            self.0
                .client
                .message("Unsaved board: Ctrl-S saves. Close again to discard, or Esc to cancel.");
            if self.0.confirming == 3 {
                return true;
            }
            self.0.confirming = 3;
            false
        } else {
            true
        }
    }
    fn error(&mut self, code: i64) {
        self.0.client.status.set("").expect("empty");
        write!(
            self.0.client.status,
            "Whiteboard: {} ({}). Board retained.",
            os::error_message(code),
            code
        )
        .expect("bounded");
        os::eprintln!("whiteboard: operation failed {}", code);
    }
    fn dialog(&mut self, action: u8) {
        self.0.client.cancel();
        self.0.dialog = action;
        self.0.replace_entry = true;
        self.0
            .entry
            .set(if self.0.path.as_str().is_empty() {
                "/data/whiteboard.mboard"
            } else {
                self.0.path.as_str()
            })
            .expect("path");
        self.0.client.message(if action == 1 {
            "Open local .mboard path; Enter opens, Esc cancels."
        } else {
            "Save local .mboard path; Enter saves, Esc cancels. Existing files: open first."
        });
    }
    fn io(&mut self) -> os::Result<()> {
        let s = &mut self.0;
        if !valid_path(s.entry.as_str()) || !s.entry.as_str().ends_with(".mboard") {
            return Err(os::INVALID);
        }
        if s.dialog == 1 {
            let n = office_storage::read(s.entry.as_str(), &mut s.record)?;
            s.client.board.load(&s.record[..n]).map_err(|e| match e {
                minik_apps::whiteboard::Error::Limit => os::TOO_LARGE,
                minik_apps::whiteboard::Error::Format => os::INVALID,
            })?;
            s.expected = Some(office_storage::fingerprint(&s.record[..n]));
            s.path = s.entry.clone();
            s.client.reset_view();
            s.client
                .message("Opened local board. Ctrl-S saves; Ctrl-O opens another.");
        } else {
            let n = s
                .client
                .board
                .encode(&mut s.record)
                .map_err(|_| os::TOO_LARGE)?;
            let mut expected = if s.entry.as_str() == s.path.as_str() {
                s.expected
            } else {
                None
            };
            s.nonce = s.nonce.wrapping_add(1);
            let result = office_storage::save(
                s.entry.as_str(),
                &s.record[..n],
                &mut expected,
                &mut s.scratch,
                s.nonce,
            );
            if result.is_ok() || result.as_ref().is_err_and(|e| e.committed) {
                s.path = s.entry.clone();
                s.expected = expected;
            }
            result.map_err(|e| e.code)?;
            s.client.board.dirty = false;
            s.client
                .message("Saved locally. Ctrl-A saves as another path; Ctrl-N creates a board.");
        }
        s.dialog = 0;
        s.confirming = 0;
        Ok(())
    }
    fn command(&mut self, action: u8) {
        if matches!(action, 1 | 4) && self.0.client.board.dirty && self.0.confirming != action {
            self.0.confirming = action;
            self.0.client.cancel();
            self.0
                .client
                .message("Unsaved board: Ctrl-S saves. Repeat New/Open to discard, Esc cancels.");
            return;
        }
        self.0.confirming = 0;
        match action {
            1 => self.dialog(1),
            2 if !self.0.path.as_str().is_empty() => {
                self.0.entry = self.0.path.clone();
                self.0.dialog = 2;
                if let Err(e) = self.io() {
                    self.error(e);
                }
            }
            2 | 5 => self.dialog(2),
            4 => {
                self.0.client.board.clear();
                self.0.client.reset_view();
                self.0.path.set("").expect("empty");
                self.0.expected = None;
                self.0
                    .client
                    .message("New local board. Choose Note, Text, Box, Oval, Arrow or Pen.");
            }
            _ => (),
        }
    }
    pub fn key(&mut self, code: u16, bytes: &[u8], r: Rect) {
        if bytes == b"\x1b" {
            self.0.dialog = 0;
            self.0.confirming = 0;
            self.0.client.key(code, bytes, r);
            return;
        }
        if self.modal() {
            if matches!(bytes, b"\r" | b"\n") {
                if let Err(e) = self.io() {
                    self.error(e);
                }
            } else {
                for b in bytes {
                    if *b == 8 || *b == 127 {
                        if self.0.replace_entry {
                            self.0.entry.set("").expect("empty");
                        }
                        self.0.replace_entry = false;
                        self.0.entry.pop();
                    } else if (32..127).contains(b) {
                        if self.0.replace_entry {
                            self.0.entry.set("").expect("empty");
                            self.0.replace_entry = false;
                        }
                        if !self.0.entry.push(*b) {
                            self.0
                                .client
                                .message("Path limit: 127 ASCII bytes. Esc cancels.");
                        }
                    }
                }
            }
            return;
        }
        match bytes {
            b"\x0e" => self.command(4),
            b"\x0f" => self.command(1),
            b"\x13" => self.command(2),
            b"\x01" => self.command(5),
            _ => {
                if !bytes.is_empty() || code == 0x153 {
                    self.0.confirming = 0;
                }
                self.0.client.key(code, bytes, r);
            }
        }
    }
    pub fn pointer(&mut self, r: Rect, x: i32, y: i32, down: bool, was_down: bool) {
        if self.modal() {
            return;
        }
        if down && !was_down {
            for i in 0..6 {
                if ui::file_button(r, i).contains(x, y) {
                    match i {
                        0 => self.command(4),
                        1 => self.command(1),
                        2 => self.command(2),
                        3 => self.0.client.zoom(-25, r),
                        4 => self.0.client.zoom(25, r),
                        _ => self.0.client.reset_view(),
                    }
                    return;
                }
            }
            self.0.confirming = 0;
            for (i, (_, tool)) in TOOLS.iter().enumerate() {
                if ui::button(r, i).contains(x, y) {
                    self.0.client.select_tool(*tool);
                    return;
                }
            }
        }
        self.0.client.pointer(r, Point { x, y }, down, was_down);
    }
    pub fn dragging(&self) -> bool {
        self.0.client.dragging()
    }
    pub fn draw(&self, row: &mut Row<'_>, r: Rect, light: bool) {
        let c = ui::canvas(r);
        let fg = if light { 0x203040 } else { 0xe9eff5 };
        row.rect(
            Rect {
                x: r.x + 1,
                y: r.y + 40,
                w: r.w - 2,
                h: r.h - 41,
            },
            if light { 0xe3e9f0 } else { 0x223342 },
        );
        for (i, label) in ["New", "Open", "Save", "-", "+", "Home"].iter().enumerate() {
            let b = ui::file_button(r, i);
            row.rect(b, if light { 0xf6f8fa } else { 0x30475d });
            row.small_text(b.x + 4, b.y + 9, label, fg);
        }
        for (i, (label, tool)) in TOOLS.iter().enumerate() {
            let b = ui::button(r, i);
            row.rect(
                b,
                if self.0.client.tool == *tool {
                    0x357de8
                } else if light {
                    0xf6f8fa
                } else {
                    0x30475d
                },
            );
            let label = if r.w < 500 {
                ["Sel", "Pan", "Note", "Text", "Box", "Oval", "Arr", "Pen"][i]
            } else {
                label
            };
            row.small_text(
                b.x + 3,
                b.y + 10,
                label,
                if self.0.client.tool == *tool {
                    0xffffff
                } else {
                    fg
                },
            );
        }
        if row.y >= c.y && row.y < c.y + c.h {
            let left = (c.x * row.scale).max(row.x);
            let right = ((c.x + c.w) * row.scale).min(row.x + row.pixels.len() as i32);
            if left < right {
                let begin = (left - row.x) as usize;
                let end = (right - row.x) as usize;
                let mut clipped = Row {
                    x: left,
                    y: row.y,
                    physical_y: row.physical_y,
                    scale: row.scale,
                    large_font: row.large_font,
                    inter2: row.inter2,
                    pixels: &mut row.pixels[begin..end],
                };
                self.0.client.draw(&mut CanvasPaint(&mut clipped), r, light);
            }
        }
        let summary = self.0.client.summary();
        row.small_text(r.x + 8, r.y + r.h - 54, summary.as_str(), fg);
        let columns = ((r.w - 16) / 6).max(1) as usize;
        let path = self.0.path.as_str();
        row.small_text(
            r.x + 8,
            r.y + r.h - 42,
            if path.is_empty() {
                "Untitled - local only"
            } else {
                &path[path.len().saturating_sub(columns)..]
            },
            fg,
        );
        for (i, chunk) in self
            .0
            .client
            .status
            .as_str()
            .as_bytes()
            .chunks(columns)
            .take(2)
            .enumerate()
        {
            row.small_text(
                r.x + 8,
                r.y + r.h - 29 + i as i32 * 11,
                core::str::from_utf8(chunk).expect("ASCII"),
                fg,
            );
        }
        if self.modal() {
            let w = (r.w - 24).min(620);
            let modal = Rect {
                x: r.x + (r.w - w) / 2,
                y: c.y + c.h / 2 - 46,
                w,
                h: 92,
            };
            row.rect(modal, if light { 0xffffff } else { 0x30475d });
            row.small_text(
                modal.x + 10,
                modal.y + 10,
                if self.0.dialog == 1 {
                    "Open local board - Enter / Esc"
                } else {
                    "Save local board - Enter / Esc"
                },
                fg,
            );
            let visible = ((w - 20) / 6).max(1) as usize;
            let entry = self.0.entry.as_str();
            row.small_text(
                modal.x + 10,
                modal.y + 33,
                &entry[entry.len().saturating_sub(visible)..],
                fg,
            );
            row.small_text(
                modal.x + 10,
                modal.y + 56,
                "Typing replaces path; Backspace erases.",
                fg,
            );
        }
    }
}
struct CanvasPaint<'a, 'b>(&'a mut Row<'b>);
impl Paint for CanvasPaint<'_, '_> {
    fn fill(&mut self, r: Rect, color: u32) {
        self.0.rect(r, color);
    }
    fn text(&mut self, at: Point, text: &str, color: u32) {
        self.0.small_text(at.x, at.y, text, color);
    }
    fn line(&mut self, a: Point, b: Point, color: u32) {
        let y = self.0.y;
        if y < a.y.min(b.y) || y > a.y.max(b.y) {
            return;
        }
        let (a, b) = if a.y <= b.y { (a, b) } else { (b, a) };
        let min_x = i64::from(a.x.min(b.x));
        let max_x = i64::from(a.x.max(b.x));
        let (left, right) = if a.y == b.y {
            (min_x, max_x)
        } else {
            let dx = i64::from(b.x) - i64::from(a.x);
            let dy = i64::from(b.y) - i64::from(a.y);
            let row = (i64::from(y) - i64::from(a.y)) * 2;
            let denominator = dy * 2;
            // Intersect the finite segment with this row's half-pixel strip.
            // Document/zoom bounds keep these products within i64, even offscreen.
            let first = dx * (row - 1).max(0);
            let last = dx * (row + 1).min(denominator);
            (
                i64::from(a.x) + (first.min(last) + dy).div_euclid(denominator),
                i64::from(a.x) + (first.max(last) + dy).div_euclid(denominator),
            )
        };
        let left = left.clamp(min_x, max_x);
        let right = right.clamp(min_x, max_x);
        self.0.rect(
            Rect {
                x: left as i32,
                y,
                w: (right - left + 1) as i32,
                h: 1,
            },
            color,
        );
    }
}
