//! Whiteboard input and painting shared by the native adapter and HOST tests.
use crate::{
    desktop::Text,
    whiteboard::{Board, Kind, Point, View, OBJECTS, POINTS},
    wm::Rect,
};
use core::fmt::Write;

#[derive(Clone, Copy, PartialEq)]
pub enum Tool {
    Select,
    Pan,
    Note,
    Text,
    Rectangle,
    Ellipse,
    Arrow,
    Pen,
}
pub const TOOLS: [(&str, Tool); 8] = [
    ("Select", Tool::Select),
    ("Pan", Tool::Pan),
    ("Note", Tool::Note),
    ("Text", Tool::Text),
    ("Box", Tool::Rectangle),
    ("Oval", Tool::Ellipse),
    ("Arrow", Tool::Arrow),
    ("Pen", Tool::Pen),
];
pub trait Paint {
    fn fill(&mut self, rect: Rect, color: u32);
    fn line(&mut self, a: Point, b: Point, color: u32);
    fn text(&mut self, at: Point, text: &str, color: u32);
}
#[derive(Clone, Copy)]
enum Drag {
    None,
    Pan { start: Point, origin: Point },
    Move { start: Point, origin: Point },
    Create { start: Point },
}
pub struct Client {
    pub board: Board,
    pub view: View,
    pub tool: Tool,
    pub selected: Option<usize>,
    pub editing: bool,
    drag: Drag,
    last_pointer: Point,
    gesture_rect: Option<Rect>,
    pub status: Text<160>,
}
impl Client {
    /// # Safety
    /// `pointer` must refer to an aligned writable uninitialized Client allocation.
    pub unsafe fn init_at(pointer: *mut Self) {
        Board::init_at(core::ptr::addr_of_mut!((*pointer).board));
        core::ptr::addr_of_mut!((*pointer).view).write(View::default());
        core::ptr::addr_of_mut!((*pointer).tool).write(Tool::Select);
        core::ptr::addr_of_mut!((*pointer).selected).write(None);
        core::ptr::addr_of_mut!((*pointer).editing).write(false);
        core::ptr::addr_of_mut!((*pointer).drag).write(Drag::None);
        core::ptr::addr_of_mut!((*pointer).last_pointer).write(Point::default());
        core::ptr::addr_of_mut!((*pointer).gesture_rect).write(None);
        core::ptr::addr_of_mut!((*pointer).status).write(Text::default());
        (*pointer).message("Choose a tool; drag to create. Enter edits text; Esc finishes.");
    }
    pub fn message(&mut self, text: &str) {
        self.status.set(text).expect("bounded Whiteboard status");
    }
    pub fn reset_view(&mut self) {
        self.view = View::default();
        self.selected = None;
        self.cancel();
    }
    pub fn cancel(&mut self) {
        self.drag = Drag::None;
        self.gesture_rect = None;
        self.editing = false;
    }
    pub fn dragging(&self) -> bool {
        !matches!(self.drag, Drag::None)
    }
    pub fn select_tool(&mut self, tool: Tool) {
        self.cancel();
        self.tool = tool;
    }
    pub fn zoom(&mut self, amount: i32, r: Rect) {
        let c = canvas(r);
        self.cancel();
        self.view.zoom_at(
            self.view.zoom + amount,
            Point {
                x: c.x + c.w / 2,
                y: c.y + c.h / 2,
            },
            c,
        );
    }
    pub fn pointer(&mut self, r: Rect, p: Point, down: bool, was_down: bool) {
        let c = canvas(r);
        if self.dragging() && self.gesture_rect != Some(r) {
            self.cancel();
            return;
        }
        if !down {
            if was_down && self.dragging() && p != self.last_pointer {
                self.pointer(r, p, true, true);
            }
            self.drag = Drag::None;
            self.gesture_rect = None;
            return;
        }
        self.last_pointer = p;
        if !was_down {
            if !c.contains(p.x, p.y) {
                return;
            }
            self.editing = false;
            self.gesture_rect = Some(r);
            let world = self.view.world(p, c);
            match self.tool {
                Tool::Pan => {
                    self.drag = Drag::Pan {
                        start: p,
                        origin: self.view.origin,
                    }
                }
                Tool::Select => {
                    self.selected = self
                        .board
                        .items()
                        .iter()
                        .rposition(|o| self.view.hit(o, p, c));
                    if let Some(i) = self.selected {
                        self.drag = Drag::Move {
                            start: world,
                            origin: self.board.items()[i].at,
                        };
                        self.message("Drag to move; Enter edits text; Delete removes selection.");
                    }
                }
                tool => {
                    let kind = match tool {
                        Tool::Note => Kind::Note,
                        Tool::Text => Kind::Text,
                        Tool::Rectangle => Kind::Rectangle,
                        Tool::Ellipse => Kind::Ellipse,
                        Tool::Arrow => Kind::Arrow,
                        _ => Kind::Pen,
                    };
                    match self.board.add(kind, world) {
                        Ok(i) => {
                            self.selected = Some(i);
                            self.drag = Drag::Create { start: world };
                            self.editing = matches!(kind, Kind::Note | Kind::Text);
                            self.message(if self.editing { "Type your text. Enter adds a line; Esc finishes." } else { "Drag to size; Select moves or deletes objects." });
                        }
                        Err(_) => self.message("Board limit: 64 objects, coordinates +/-30000. Delete an object or pan back."),
                    }
                }
            }
            return;
        }
        let p = Point {
            x: p.x.clamp(c.x, c.x + c.w - 1),
            y: p.y.clamp(c.y, c.y + c.h - 1),
        };
        let world = self.view.world(p, c);
        match self.drag {
            Drag::Pan { start, origin } => {
                self.view.origin = Point {
                    x: (origin.x - (p.x - start.x) * 100 / self.view.zoom).clamp(-30000, 30000),
                    y: (origin.y - (p.y - start.y) * 100 / self.view.zoom).clamp(-30000, 30000),
                };
            }
            Drag::Move { start, origin } => {
                if let Some(o) = self.selected.and_then(|i| self.board.get_mut(i)) {
                    let at = Point {
                        x: (origin.x + world.x - start.x).clamp(-30000, 30000),
                        y: (origin.y + world.y - start.y).clamp(-30000, 30000),
                    };
                    if o.at != at {
                        o.at = at;
                        self.board.dirty = true;
                    }
                }
            }
            Drag::Create { start } => {
                if let Some(o) = self.selected.and_then(|i| self.board.get_mut(i)) {
                    let dx = (world.x - start.x).clamp(-4096, 4096);
                    let dy = (world.y - start.y).clamp(-4096, 4096);
                    if o.kind == Kind::Pen {
                        let point = Point { x: dx, y: dy };
                        let last = o.points[o.count - 1];
                        let threshold = (400 / self.view.zoom).max(1);
                        if (last.x - point.x).abs().max((last.y - point.y).abs()) >= threshold {
                            if o.count == POINTS {
                                self.message(
                                    "Stroke limit: 64 points. Release and start another stroke.",
                                );
                                return;
                            }
                            o.points[o.count] = point;
                            o.count += 1;
                        }
                    } else if o.kind == Kind::Arrow {
                        o.w = dx;
                        o.h = dy;
                    } else {
                        o.at = Point {
                            x: (start.x + dx.min(0)).clamp(-30000, 30000),
                            y: (start.y + dy.min(0)).clamp(-30000, 30000),
                        };
                        o.w = dx.abs().max(40);
                        o.h = dy.abs().max(30);
                    }
                    self.board.dirty = true;
                }
            }
            Drag::None => (),
        }
    }
    pub fn key(&mut self, code: u16, bytes: &[u8], r: Rect) {
        if bytes == b"\x1b" {
            self.cancel();
            self.message("Select a tool, or Ctrl-S to save locally.");
            return;
        }
        if code == 0x149 {
            self.zoom(25, r);
            return;
        }
        if code == 0x151 {
            self.zoom(-25, r);
            return;
        }
        if code == 0x147 {
            self.reset_view();
            return;
        }
        if code == 0x153 || bytes == b"\x7f" {
            self.cancel();
            if let Some(i) = self.selected.take() {
                self.board.delete(i);
            }
            return;
        }
        if !self.editing {
            if matches!(bytes, b"\r" | b"\n") {
                if self
                    .selected
                    .is_some_and(|i| !matches!(self.board.items()[i].kind, Kind::Arrow | Kind::Pen))
                {
                    self.editing = true;
                    self.message(
                        "Editing selection. Enter adds a line; Esc finishes; Backspace erases.",
                    );
                }
            } else if bytes == b"+" || bytes == b"=" {
                self.zoom(25, r);
            } else if bytes == b"-" {
                self.zoom(-25, r);
            } else if bytes == b"0" {
                self.view = View::default();
            }
            return;
        }
        let Some(o) = self.selected.and_then(|i| self.board.get_mut(i)) else {
            return;
        };
        let mut rejected = false;
        let mut changed = false;
        for b in bytes {
            if *b == 8 || *b == 127 {
                if !o.text.as_str().is_empty() {
                    o.text.pop();
                    changed = true;
                }
            } else if *b == 13 || *b == 10 {
                if o.text.as_str().bytes().filter(|b| *b == b'\n').count() >= 7
                    || o.text.write_str("\n").is_err()
                {
                    rejected = true;
                } else {
                    changed = true;
                }
            } else if (32..127).contains(b) {
                if o.text.push(*b) {
                    changed = true;
                } else {
                    rejected = true;
                }
            }
        }
        self.board.dirty |= changed;
        if rejected {
            self.message("Text limit: 192 ASCII bytes / 8 lines per object.");
        }
    }
    pub fn draw(&self, paint: &mut impl Paint, r: Rect, light: bool) {
        let c = canvas(r);
        let bg = if light { 0xf3f5f8 } else { 0x18232d };
        paint.fill(c, bg);
        for (i, o) in self.board.items().iter().enumerate() {
            let a = self.view.screen(o.at, c);
            let b = self.view.screen(
                Point {
                    x: o.at.x + o.w,
                    y: o.at.y + o.h,
                },
                c,
            );
            let color = if self.selected == Some(i) {
                0x357de8
            } else if light {
                0x42566c
            } else {
                0xb9cde0
            };
            let bounds = Rect {
                x: a.x,
                y: a.y,
                w: (b.x - a.x).max(1),
                h: (b.y - a.y).max(1),
            };
            match o.kind {
                Kind::Arrow => {
                    paint.line(a, b, color);
                    let dx = b.x - a.x;
                    let dy = b.y - a.y;
                    let size = dx.abs().max(dy.abs()).max(1);
                    for side in [-1, 1] {
                        paint.line(
                            b,
                            Point {
                                x: b.x - dx * 12 / size + side * dy * 6 / size,
                                y: b.y - dy * 12 / size - side * dx * 6 / size,
                            },
                            color,
                        );
                    }
                }
                Kind::Pen => {
                    let point = |p: Point| {
                        self.view.screen(
                            Point {
                                x: o.at.x + p.x,
                                y: o.at.y + p.y,
                            },
                            c,
                        )
                    };
                    if o.count == 1 {
                        paint.fill(
                            Rect {
                                x: a.x,
                                y: a.y,
                                w: 2,
                                h: 2,
                            },
                            color,
                        );
                    }
                    for pair in o.points[..o.count].windows(2) {
                        paint.line(point(pair[0]), point(pair[1]), color);
                    }
                }
                Kind::Ellipse => {
                    const CIRCLE: [(i32, i32); 17] = [
                        (100, 0),
                        (92, 38),
                        (71, 71),
                        (38, 92),
                        (0, 100),
                        (-38, 92),
                        (-71, 71),
                        (-92, 38),
                        (-100, 0),
                        (-92, -38),
                        (-71, -71),
                        (-38, -92),
                        (0, -100),
                        (38, -92),
                        (71, -71),
                        (92, -38),
                        (100, 0),
                    ];
                    let p = |v: (i32, i32)| Point {
                        x: a.x + bounds.w / 2 + v.0 * bounds.w / 200,
                        y: a.y + bounds.h / 2 + v.1 * bounds.h / 200,
                    };
                    for pair in CIRCLE.windows(2) {
                        paint.line(p(pair[0]), p(pair[1]), color);
                    }
                }
                _ => {
                    if o.kind == Kind::Note {
                        paint.fill(bounds, 0xffe6a1);
                    }
                    if o.kind != Kind::Text || self.selected == Some(i) {
                        outline(paint, bounds, color);
                    }
                }
            }
            if !matches!(o.kind, Kind::Pen | Kind::Arrow) {
                let text_color = if o.kind == Kind::Note || light {
                    0x203040
                } else {
                    0xe9eff5
                };
                let max_cols = ((bounds.w - 12) / 6).max(1) as usize;
                let mut x = 0;
                let mut y = 0;
                for byte in o.text.as_str().bytes() {
                    if byte == b'\n' || x == max_cols {
                        x = 0;
                        y += 1;
                        if byte == b'\n' {
                            continue;
                        }
                    }
                    if 8 + y * 10 + 7 > bounds.h {
                        break;
                    }
                    let one = [byte];
                    paint.text(
                        Point {
                            x: a.x + 6 + x as i32 * 6,
                            y: a.y + 8 + y * 10,
                        },
                        core::str::from_utf8(&one).expect("ASCII"),
                        text_color,
                    );
                    x += 1;
                }
                if o.text.as_str().is_empty() && self.selected == Some(i) {
                    paint.text(
                        Point {
                            x: a.x + 6,
                            y: a.y + 8,
                        },
                        if self.editing {
                            "Type..."
                        } else {
                            "Enter: text"
                        },
                        text_color,
                    );
                }
            }
        }
    }
    pub fn summary(&self) -> Text<80> {
        let mut s = Text::default();
        write!(
            s,
            "{}%  {}/{} objects{}",
            self.view.zoom,
            self.board.items().len(),
            OBJECTS,
            if self.board.dirty { "  * unsaved" } else { "" }
        )
        .expect("bounded");
        s
    }
}
pub fn canvas(r: Rect) -> Rect {
    Rect {
        x: r.x + 1,
        y: r.y + 104,
        w: (r.w - 2).max(1),
        h: (r.h - 164).max(1),
    }
}
pub fn button(r: Rect, index: usize) -> Rect {
    let step = ((r.w - 12) / 8).max(1);
    Rect {
        x: r.x + 6 + index as i32 * step,
        y: r.y + 72,
        w: (step - 2).max(1),
        h: 27,
    }
}
pub fn file_button(r: Rect, index: usize) -> Rect {
    let step = ((r.w - 12) / 6).max(1);
    Rect {
        x: r.x + 6 + index as i32 * step,
        y: r.y + 42,
        w: (step - 2).max(1),
        h: 26,
    }
}
fn outline(paint: &mut impl Paint, r: Rect, color: u32) {
    for (a, b) in [
        ((r.x, r.y), (r.x + r.w - 1, r.y)),
        ((r.x, r.y + r.h - 1), (r.x + r.w - 1, r.y + r.h - 1)),
        ((r.x, r.y), (r.x, r.y + r.h - 1)),
        ((r.x + r.w - 1, r.y), (r.x + r.w - 1, r.y + r.h - 1)),
    ] {
        paint.line(Point { x: a.0, y: a.1 }, Point { x: b.0, y: b.1 }, color);
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::boxed::Box;
    fn client() -> Box<Client> {
        let mut storage = Box::<Client>::new_uninit();
        unsafe {
            Client::init_at(storage.as_mut_ptr());
            storage.assume_init()
        }
    }
    #[test]
    fn note_edit_zoom_select_move_delete_and_focus_loss() {
        let mut c = client();
        let r = Rect {
            x: 90,
            y: 60,
            w: 720,
            h: 500,
        };
        let p = Point { x: 300, y: 300 };
        c.select_tool(Tool::Note);
        c.pointer(r, p, true, false);
        c.pointer(r, p, false, true);
        c.key(0, b"Plan\rnext\x08!", r);
        assert_eq!(c.board.items()[0].text.as_str(), "Plan\nnex!");
        c.key(0, b"\x1b", r);
        c.zoom(50, r);
        c.select_tool(Tool::Select);
        let hit = c.view.screen(c.board.items()[0].at, canvas(r));
        let hit = Point {
            x: hit.x + 10,
            y: hit.y + 10,
        };
        c.pointer(r, hit, true, false);
        assert_eq!(c.selected, Some(0));
        let before = c.board.items()[0].at;
        c.pointer(
            r,
            Point {
                x: hit.x + 30,
                y: hit.y + 15,
            },
            true,
            true,
        );
        assert_eq!(
            c.board.items()[0].at,
            Point {
                x: before.x + 20,
                y: before.y + 10
            }
        );
        c.cancel();
        let after = c.board.items()[0].at;
        c.pointer(
            r,
            Point {
                x: hit.x + 60,
                y: hit.y + 60,
            },
            true,
            true,
        );
        assert_eq!(c.board.items()[0].at, after);
        let moved_hit = c.view.screen(after, canvas(r));
        let moved_hit = Point {
            x: moved_hit.x + 10,
            y: moved_hit.y + 10,
        };
        c.pointer(r, moved_hit, true, false);
        c.pointer(
            Rect { w: 980, ..r },
            Point {
                x: hit.x + 100,
                y: hit.y + 100,
            },
            true,
            true,
        );
        assert_eq!(c.board.items()[0].at, after);
        assert!(!c.dragging());
        c.key(0x153, b"", r);
        assert!(c.board.items().is_empty());
        assert!(c.board.dirty);
    }
    #[test]
    fn strokes_and_text_stop_at_visible_limits() {
        let mut c = client();
        let r = Rect {
            x: 0,
            y: 40,
            w: 1200,
            h: 600,
        };
        c.select_tool(Tool::Pen);
        c.pointer(r, Point { x: 20, y: 200 }, true, false);
        for i in 1..100 {
            c.pointer(
                r,
                Point {
                    x: 20 + i * 5,
                    y: 200,
                },
                true,
                true,
            );
        }
        assert_eq!(c.board.items()[0].count, POINTS);
        assert!(c.status.as_str().contains("Stroke limit"));
        c.pointer(r, Point { x: 520, y: 200 }, false, true);
        c.select_tool(Tool::Text);
        c.pointer(r, Point { x: 50, y: 300 }, true, false);
        c.pointer(r, Point { x: 50, y: 300 }, false, true);
        c.key(0, &[b'a'; 193], r);
        assert_eq!(c.board.items()[1].text.as_str().len(), 192);
        assert!(c.status.as_str().contains("Text limit"));
        c.key(0, b"\x08\r\r\r\r\r\r\r\r", r);
        assert!(c.board.items()[1].text.as_str().len() <= 192);
        c.select_tool(Tool::Arrow);
        c.pointer(r, Point { x: 600, y: 200 }, true, false);
        c.pointer(r, Point { x: 700, y: 250 }, false, true);
        assert_eq!((c.board.items()[2].w, c.board.items()[2].h), (100, 50));
    }
    #[test]
    fn responsive_layout_keeps_tools_canvas_and_status_below_chrome() {
        for (w, h) in [(320, 220), (480, 320), (980, 600), (1280, 728)] {
            let r = Rect { x: 30, y: 40, w, h };
            let c = canvas(r);
            assert!(c.y >= r.y + 40);
            assert!(c.y + c.h <= r.y + r.h - 60);
            assert!(c.x + c.w < r.x + r.w);
            for i in 0..8 {
                let b = button(r, i);
                assert!(b.y >= r.y + 40 && b.y + b.h < c.y);
                assert!(b.x > r.x && b.x + b.w < r.x + r.w);
            }
            let mut client = client();
            client.select_tool(Tool::Rectangle);
            client.pointer(
                r,
                Point {
                    x: c.x + 10,
                    y: c.y + 10,
                },
                true,
                false,
            );
            client.pointer(
                r,
                Point {
                    x: c.x + c.w - 8,
                    y: c.y + c.h - 8,
                },
                true,
                true,
            );
            client.pointer(
                r,
                Point {
                    x: c.x + c.w - 8,
                    y: c.y + c.h - 8,
                },
                false,
                true,
            );
            client.select_tool(Tool::Select);
            client.pointer(
                r,
                Point {
                    x: c.x + 15,
                    y: c.y + 15,
                },
                true,
                false,
            );
            assert_eq!(client.selected, Some(0));
        }
    }
}
