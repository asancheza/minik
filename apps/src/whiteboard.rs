//! Bounded, local-only Whiteboard document and shared canvas coordinates.
use crate::{desktop::Text, wm::Rect};

pub const OBJECTS: usize = 64;
pub const POINTS: usize = 64;
pub const TEXT: usize = 192;
pub const FILE_BYTES: usize = 64 * 1024;
const MAGIC: &[u8; 8] = b"MWBOARD1";
const EDGE: i32 = 30_000;
const EXTENT: i32 = 4096;

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(u8)]
pub enum Kind {
    Note,
    Text,
    Rectangle,
    Ellipse,
    Arrow,
    Pen,
}
impl Kind {
    fn parse(value: u8) -> Result<Self, Error> {
        match value {
            0 => Ok(Self::Note),
            1 => Ok(Self::Text),
            2 => Ok(Self::Rectangle),
            3 => Ok(Self::Ellipse),
            4 => Ok(Self::Arrow),
            5 => Ok(Self::Pen),
            _ => Err(Error::Format),
        }
    }
}
#[derive(Clone)]
pub struct Object {
    pub kind: Kind,
    pub at: Point,
    pub w: i32,
    pub h: i32,
    pub text: Text<TEXT>,
    pub points: [Point; POINTS],
    pub count: usize,
}
impl Object {
    pub fn new(kind: Kind, at: Point) -> Self {
        Self {
            kind,
            at,
            w: 160,
            h: 100,
            text: Text::default(),
            points: [Point::default(); POINTS],
            count: if kind == Kind::Pen { 1 } else { 0 },
        }
    }
    fn valid(&self) -> bool {
        self.at.x.unsigned_abs() <= EDGE as u32
            && self.at.y.unsigned_abs() <= EDGE as u32
            && self.w.unsigned_abs() <= EXTENT as u32
            && self.h.unsigned_abs() <= EXTENT as u32
            && (matches!(self.kind, Kind::Arrow | Kind::Pen) || (self.w > 0 && self.h > 0))
            && self.count <= POINTS
            && (if self.kind == Kind::Pen {
                self.count > 0
            } else {
                self.count == 0
            })
            && self.points[..self.count]
                .iter()
                .all(|p| p.x.unsigned_abs() <= EXTENT as u32 && p.y.unsigned_abs() <= EXTENT as u32)
            && self
                .text
                .as_str()
                .bytes()
                .all(|b| (32..127).contains(&b) || b == b'\n')
            && self.text.as_str().bytes().filter(|b| *b == b'\n').count() <= 7
    }
}
#[derive(Debug, PartialEq)]
pub enum Error {
    Format,
    Limit,
}
pub struct Board {
    items: [Object; OBJECTS],
    len: usize,
    pub dirty: bool,
}
impl Board {
    /// Initialize directly in an allocated mapping; never construct the document on the WM stack.
    ///
    /// # Safety
    /// `pointer` must be aligned, writable and valid for a complete, uninitialized Board.
    pub unsafe fn init_at(pointer: *mut Self) {
        for i in 0..OBJECTS {
            core::ptr::addr_of_mut!((*pointer).items)
                .cast::<Object>()
                .add(i)
                .write(Object::new(Kind::Note, Point::default()));
        }
        core::ptr::addr_of_mut!((*pointer).len).write(0);
        core::ptr::addr_of_mut!((*pointer).dirty).write(false);
    }
    pub fn items(&self) -> &[Object] {
        &self.items[..self.len]
    }
    pub fn get_mut(&mut self, index: usize) -> Option<&mut Object> {
        self.items[..self.len].get_mut(index)
    }
    pub fn clear(&mut self) {
        self.len = 0;
        self.dirty = false;
    }
    pub fn add(&mut self, kind: Kind, at: Point) -> Result<usize, Error> {
        if self.len == OBJECTS
            || at.x.unsigned_abs() > EDGE as u32
            || at.y.unsigned_abs() > EDGE as u32
        {
            return Err(Error::Limit);
        }
        let index = self.len;
        self.items[index] = Object::new(kind, at);
        self.len += 1;
        self.dirty = true;
        Ok(index)
    }
    pub fn delete(&mut self, index: usize) {
        if index < self.len {
            self.items[index..self.len].rotate_left(1);
            self.len -= 1;
            self.dirty = true;
        }
    }
    pub fn encode(&self, out: &mut [u8]) -> Result<usize, Error> {
        if self.items().iter().any(|o| !o.valid()) {
            return Err(Error::Format);
        }
        let needed = 10
            + self
                .items()
                .iter()
                .map(|o| 20 + o.text.as_str().len() + o.count * 8)
                .sum::<usize>();
        if needed > FILE_BYTES || needed > out.len() {
            return Err(Error::Limit);
        }
        out[..8].copy_from_slice(MAGIC);
        out[8..10].copy_from_slice(&(self.len as u16).to_le_bytes());
        let mut at = 10;
        for o in self.items() {
            out[at] = o.kind as u8;
            out[at + 1] = o.count as u8;
            out[at + 2..at + 4].copy_from_slice(&(o.text.as_str().len() as u16).to_le_bytes());
            at += 4;
            for value in [o.at.x, o.at.y, o.w, o.h] {
                out[at..at + 4].copy_from_slice(&value.to_le_bytes());
                at += 4;
            }
            let text = o.text.as_str().as_bytes();
            out[at..at + text.len()].copy_from_slice(text);
            at += text.len();
            for p in &o.points[..o.count] {
                for value in [p.x, p.y] {
                    out[at..at + 4].copy_from_slice(&value.to_le_bytes());
                    at += 4;
                }
            }
        }
        Ok(at)
    }
    /// Validate the complete file before replacing a single live object.
    pub fn load(&mut self, bytes: &[u8]) -> Result<(), Error> {
        Self::decode(bytes, None)?;
        Self::decode(bytes, Some(self))
    }
    fn decode(bytes: &[u8], mut target: Option<&mut Board>) -> Result<(), Error> {
        if bytes.len() > FILE_BYTES {
            return Err(Error::Limit);
        }
        let mut input = Input { bytes, at: 0 };
        if input.take(8)? != MAGIC {
            return Err(Error::Format);
        }
        let n = input.u16()? as usize;
        if n > OBJECTS {
            return Err(Error::Limit);
        }
        for index in 0..n {
            let kind = Kind::parse(input.take(1)?[0])?;
            let count = input.take(1)?[0] as usize;
            let length = input.u16()? as usize;
            if count > POINTS || length > TEXT {
                return Err(Error::Limit);
            }
            let mut object = Object::new(
                kind,
                Point {
                    x: input.i32()?,
                    y: input.i32()?,
                },
            );
            object.w = input.i32()?;
            object.h = input.i32()?;
            let text = core::str::from_utf8(input.take(length)?).map_err(|_| Error::Format)?;
            object.text.set(text).map_err(|_| Error::Format)?;
            object.count = count;
            for p in &mut object.points[..count] {
                *p = Point {
                    x: input.i32()?,
                    y: input.i32()?,
                };
            }
            if !object.valid() {
                return Err(Error::Format);
            }
            if let Some(board) = target.as_deref_mut() {
                board.items[index] = object;
            }
        }
        if input.at != bytes.len() {
            return Err(Error::Format);
        }
        if let Some(board) = target {
            board.len = n;
            board.dirty = false;
        }
        Ok(())
    }
}
struct Input<'a> {
    bytes: &'a [u8],
    at: usize,
}
impl<'a> Input<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        let end = self.at.checked_add(n).ok_or(Error::Format)?;
        let value = self.bytes.get(self.at..end).ok_or(Error::Format)?;
        self.at = end;
        Ok(value)
    }
    fn u16(&mut self) -> Result<u16, Error> {
        Ok(u16::from_le_bytes(
            self.take(2)?.try_into().map_err(|_| Error::Format)?,
        ))
    }
    fn i32(&mut self) -> Result<i32, Error> {
        Ok(i32::from_le_bytes(
            self.take(4)?.try_into().map_err(|_| Error::Format)?,
        ))
    }
}

#[derive(Clone, Copy)]
pub struct View {
    pub origin: Point,
    pub zoom: i32,
}
impl Default for View {
    fn default() -> Self {
        Self {
            origin: Point::default(),
            zoom: 100,
        }
    }
}
impl View {
    pub fn screen(&self, p: Point, canvas: Rect) -> Point {
        Point {
            x: canvas.x + (p.x - self.origin.x) * self.zoom / 100,
            y: canvas.y + (p.y - self.origin.y) * self.zoom / 100,
        }
    }
    pub fn world(&self, p: Point, canvas: Rect) -> Point {
        Point {
            x: self.origin.x + (p.x - canvas.x) * 100 / self.zoom,
            y: self.origin.y + (p.y - canvas.y) * 100 / self.zoom,
        }
    }
    pub fn zoom_at(&mut self, zoom: i32, anchor: Point, canvas: Rect) {
        let before = self.world(anchor, canvas);
        self.zoom = zoom.clamp(25, 200);
        let after = self.world(anchor, canvas);
        self.origin.x = (self.origin.x + before.x - after.x).clamp(-EDGE, EDGE);
        self.origin.y = (self.origin.y + before.y - after.y).clamp(-EDGE, EDGE);
    }
    pub fn hit(&self, object: &Object, p: Point, canvas: Rect) -> bool {
        if !canvas.contains(p.x, p.y) {
            return false;
        }
        let a = self.screen(object.at, canvas);
        let b = self.screen(
            Point {
                x: object.at.x + object.w,
                y: object.at.y + object.h,
            },
            canvas,
        );
        match object.kind {
            Kind::Arrow => near(p, a, b),
            Kind::Pen => {
                let point = |p: Point| {
                    self.screen(
                        Point {
                            x: object.at.x + p.x,
                            y: object.at.y + p.y,
                        },
                        canvas,
                    )
                };
                (object.count == 1 && near(p, a, a))
                    || object.points[..object.count]
                        .windows(2)
                        .any(|s| near(p, point(s[0]), point(s[1])))
            }
            Kind::Ellipse => {
                let w = i64::from((b.x - a.x).max(1));
                let h = i64::from((b.y - a.y).max(1));
                let x = i64::from(p.x * 2 - a.x - b.x) * 1000 / w;
                let y = i64::from(p.y * 2 - a.y - b.y) * 1000 / h;
                x * x + y * y <= 1_000_000
            }
            _ => Rect {
                x: a.x,
                y: a.y,
                w: (b.x - a.x).max(1),
                h: (b.y - a.y).max(1),
            }
            .contains(p.x, p.y),
        }
    }
}
fn near(p: Point, a: Point, b: Point) -> bool {
    let dx = i64::from(b.x - a.x);
    let dy = i64::from(b.y - a.y);
    let px = i64::from(p.x - a.x);
    let py = i64::from(p.y - a.y);
    let length = dx * dx + dy * dy;
    let dot = (px * dx + py * dy).clamp(0, length);
    let (x, y) = if length == 0 {
        (px, py)
    } else {
        (px - dot * dx / length, py - dot * dy / length)
    };
    x * x + y * y <= 36
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::{boxed::Box, vec};
    pub fn board() -> Box<Board> {
        let mut storage = Box::<Board>::new_uninit();
        unsafe {
            Board::init_at(storage.as_mut_ptr());
            storage.assume_init()
        }
    }
    #[test]
    fn every_kind_roundtrips_and_corrupt_load_preserves_live_board() {
        let mut b = board();
        for kind in [
            Kind::Note,
            Kind::Text,
            Kind::Rectangle,
            Kind::Ellipse,
            Kind::Arrow,
            Kind::Pen,
        ] {
            let i = b.add(kind, Point { x: -40, y: 120 }).unwrap();
            let o = b.get_mut(i).unwrap();
            o.text.set("Hello\nboard").unwrap();
            if kind == Kind::Arrow {
                o.w = -180;
            }
            if kind == Kind::Pen {
                o.count = 2;
                o.points[1] = Point { x: 30, y: -50 };
            }
        }
        let mut bytes = vec![0; FILE_BYTES];
        let n = b.encode(&mut bytes).unwrap();
        let mut loaded = board();
        loaded.load(&bytes[..n]).unwrap();
        assert_eq!(loaded.items().len(), 6);
        assert_eq!(loaded.items()[4].w, -180);
        assert_eq!(loaded.items()[5].points[1], Point { x: 30, y: -50 });
        assert_eq!(loaded.items()[0].text.as_str(), "Hello\nboard");
        for cut in 0..n {
            assert!(loaded.load(&bytes[..cut]).is_err());
            assert_eq!(loaded.items().len(), 6);
        }
        bytes[n] = 9;
        assert!(loaded.load(&bytes[..n + 1]).is_err());
        bytes[14..18].copy_from_slice(&i32::MIN.to_le_bytes());
        assert!(loaded.load(&bytes[..n]).is_err());
        assert_eq!(loaded.items()[0].at.x, -40);
    }
    #[test]
    fn object_limit_and_worst_case_file_are_bounded() {
        let mut b = board();
        for _ in 0..OBJECTS {
            let i = b.add(Kind::Pen, Point::default()).unwrap();
            let o = b.get_mut(i).unwrap();
            o.count = POINTS;
            o.text
                .set(core::str::from_utf8(&[b'a'; TEXT]).unwrap())
                .unwrap();
        }
        assert_eq!(b.add(Kind::Note, Point::default()), Err(Error::Limit));
        let mut bytes = vec![0; FILE_BYTES];
        let n = b.encode(&mut bytes).unwrap();
        assert!(n < FILE_BYTES);
        b.load(&bytes[..n]).unwrap();
        assert_eq!(b.items().len(), OBJECTS);
        assert_eq!(b.encode(&mut [0; 20]), Err(Error::Limit));
        assert!(core::mem::size_of::<Board>() < 50 * 1024);
    }
    #[test]
    fn zoom_pan_and_hit_use_identical_coordinates() {
        let canvas = Rect {
            x: 101,
            y: 143,
            w: 640,
            h: 360,
        };
        let o = Object::new(Kind::Note, Point { x: -100, y: 80 });
        for zoom in [25, 50, 100, 150, 200] {
            let mut view = View {
                origin: Point { x: -220, y: -50 },
                zoom,
            };
            let p = Point { x: -60, y: 100 };
            let screen = view.screen(p, canvas);
            let restored = view.world(screen, canvas);
            assert!((restored.x - p.x).abs() <= 100 / zoom);
            assert!((restored.y - p.y).abs() <= 100 / zoom);
            assert!(view.hit(&o, screen, canvas));
            let anchor = Point { x: 401, y: 303 };
            let world = view.world(anchor, canvas);
            view.zoom_at(100, anchor, canvas);
            assert_eq!(view.world(anchor, canvas), world);
            assert!(!view.hit(
                &o,
                Point {
                    x: canvas.x,
                    y: canvas.y - 1
                },
                canvas
            ));
        }
    }
}
