#![no_std]

pub const VERSION: u8 = 1;
pub const HEADER: usize = 16;
pub const MAX_FRAME: usize = 8192;
pub const MAX_OPS: usize = 256;
pub const MAX_TEXT: usize = 96;
pub const MAX_WIDTH: u16 = 1280;
pub const MAX_HEIGHT: u16 = 800;
pub const EVENT_SIZE: usize = 24;
pub const FRAME: u8 = 16;
pub const ERROR: u8 = 17;
pub const SURFACE_BEGIN: u8 = 18;
pub const SURFACE_ROWS: u8 = 19;
pub const CAPABILITIES: u8 = 20;
pub const CLOSE_DECISION: u8 = 21;
pub const ALIVE: u8 = 22;
pub const INVALIDATE: u8 = 23;
pub const CAP_CLOSE_GUARD: u8 = 1;
pub const CAP_ASYNC_PAINT: u8 = 2;
pub const CAP_SCALED_SURFACE: u8 = 4;
pub const KNOWN_CAPABILITIES: u8 = CAP_CLOSE_GUARD | CAP_ASYNC_PAINT | CAP_SCALED_SURFACE;
pub const MAX_SURFACE: u16 = 256;

pub fn surface_sample_offset(
    source: (u16, u16),
    destination: (u16, u16),
    point: (u16, u16),
) -> Result<usize, Fault> {
    SurfaceTransfer::new(source.0, source.1)?;
    if destination.0 == 0 || destination.1 == 0
        || destination.0 > MAX_WIDTH || destination.1 > MAX_HEIGHT
        || point.0 >= destination.0 || point.1 >= destination.1 {
        return Err(Fault::Geometry);
    }
    let x = u32::from(point.0) * u32::from(source.0) / u32::from(destination.0);
    let y = u32::from(point.1) * u32::from(source.1) / u32::from(destination.1);
    Ok((y as usize * usize::from(source.0) + x as usize) * 2)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseDecision {
    Wait = 1,
    Cancel = 2,
    Accept = 3,
}
impl CloseDecision {
    pub fn decode(value: u8) -> Result<Self, Fault> {
        match value {
            1 => Ok(Self::Wait),
            2 => Ok(Self::Cancel),
            3 => Ok(Self::Accept),
            _ => Err(Fault::Record),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseGuard {
    Legacy,
    Ready,
    Queued,
    Requested,
    Waiting,
    Accepted,
}
impl CloseGuard {
    pub fn decide(&mut self, decision: CloseDecision) -> Result<(), Fault> {
        if !matches!(self, Self::Requested | Self::Waiting) {
            return Err(Fault::Sequence);
        }
        *self = match decision {
            CloseDecision::Wait => Self::Waiting,
            CloseDecision::Cancel => Self::Ready,
            CloseDecision::Accept => Self::Accepted,
        };
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SurfaceTransfer {
    width: u16,
    height: u16,
    next: u16,
}
impl SurfaceTransfer {
    pub fn new(width: u16, height: u16) -> Result<Self, Fault> {
        if width == 0 || height == 0 || width > MAX_SURFACE || height > MAX_SURFACE {
            return Err(Fault::Geometry);
        }
        Ok(Self {
            width,
            height,
            next: 0,
        })
    }
    pub fn dimensions(self) -> (u16, u16) {
        (self.width, self.height)
    }
    pub fn complete(self) -> bool {
        self.next == self.height
    }
    pub fn rows<'a>(&mut self, b: &'a [u8]) -> Result<(usize, &'a [u8]), Fault> {
        if b.len() < 6 {
            return Err(Fault::Truncated);
        }
        let y = u16_at(b, 0);
        let width = u16_at(b, 2);
        let rows = u16_at(b, 4);
        if y != self.next
            || width != self.width
            || rows == 0
            || u32::from(y) + u32::from(rows) > u32::from(self.height)
        {
            return Err(Fault::Geometry);
        }
        let pixels = usize::from(width) * usize::from(rows);
        if pixels > 2048 || b.len() != 6 + pixels * 2 {
            return Err(Fault::Length);
        }
        let offset = usize::from(y) * usize::from(width) * 2;
        self.next += rows;
        Ok((offset, &b[6..]))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    Header,
    Version,
    Length,
    Ownership,
    Sequence,
    Geometry,
    Record,
    Text,
    Capacity,
    Truncated,
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}
fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub kind: u8,
    pub length: u16,
    pub generation: u32,
    pub sequence: u32,
}
impl Header {
    pub fn encode(self) -> [u8; HEADER] {
        let mut b = [0; HEADER];
        b[..4].copy_from_slice(b"MGUI");
        b[4] = VERSION;
        b[5] = self.kind;
        b[6..8].copy_from_slice(&self.length.to_le_bytes());
        b[8..12].copy_from_slice(&self.generation.to_le_bytes());
        b[12..16].copy_from_slice(&self.sequence.to_le_bytes());
        b
    }
    pub fn decode(b: &[u8; HEADER]) -> Result<Self, Fault> {
        if &b[..4] != b"MGUI" {
            return Err(Fault::Header);
        }
        if b[4] != VERSION {
            return Err(Fault::Version);
        }
        let h = Self {
            kind: b[5],
            length: u16_at(b, 6),
            generation: u32_at(b, 8),
            sequence: u32_at(b, 12),
        };
        if h.generation == 0 || h.sequence == 0 {
            return Err(Fault::Ownership);
        }
        if !matches!(
            h.kind,
            1..=8
                | FRAME
                | ERROR
                | SURFACE_BEGIN
                | SURFACE_ROWS
                | CAPABILITIES
                | CLOSE_DECISION
                | ALIVE
                | INVALIDATE
        ) {
            return Err(Fault::Record);
        }
        if h.length as usize > MAX_FRAME
            || (h.kind <= 8 && h.length as usize != EVENT_SIZE)
            || (matches!(h.kind, CAPABILITIES | CLOSE_DECISION | ALIVE | INVALIDATE)
                && h.length != 1)
            || (h.kind == ERROR && !(1..=MAX_TEXT as u16).contains(&h.length))
            || (h.kind == SURFACE_BEGIN && h.length != 4)
            || (h.kind == SURFACE_ROWS && !(6..=4102).contains(&h.length))
        {
            return Err(Fault::Length);
        }
        Ok(h)
    }
    pub fn reply(self, generation: u32, sequence: u32) -> Result<(), Fault> {
        if self.generation != generation {
            return Err(Fault::Ownership);
        }
        if self.sequence != sequence {
            return Err(Fault::Sequence);
        }
        if !matches!(
            self.kind,
            FRAME | ERROR | SURFACE_BEGIN | SURFACE_ROWS | CAPABILITIES | CLOSE_DECISION | ALIVE
        ) {
            return Err(Fault::Record);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct View {
    pub width: u16,
    pub height: u16,
    pub scale: u8,
    pub light: bool,
    pub focused: bool,
}
impl View {
    pub fn validate(self) -> Result<(), Fault> {
        if self.width == 0
            || self.height == 0
            || self.width > MAX_WIDTH
            || self.height > MAX_HEIGHT
            || !matches!(self.scale, 1 | 2)
        {
            return Err(Fault::Geometry);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Configure(View),
    Pointer {
        x: u16,
        y: u16,
        buttons: u8,
    },
    Key {
        scan: u32,
        bytes: [u8; 8],
        length: u8,
    },
    Focus(bool),
    Close,
}
impl Event {
    pub fn encode(self) -> Result<(u8, [u8; EVENT_SIZE]), Fault> {
        let mut b = [0; EVENT_SIZE];
        let kind = match self {
            Self::Configure(v) => {
                v.validate()?;
                b[..2].copy_from_slice(&v.width.to_le_bytes());
                b[2..4].copy_from_slice(&v.height.to_le_bytes());
                b[4] = v.scale;
                b[5] = u8::from(v.light);
                b[6] = u8::from(v.focused);
                1
            }
            Self::Pointer { x, y, buttons } => {
                if x >= MAX_WIDTH || y >= MAX_HEIGHT || buttons > 7 {
                    return Err(Fault::Geometry);
                }
                b[..2].copy_from_slice(&x.to_le_bytes());
                b[2..4].copy_from_slice(&y.to_le_bytes());
                b[4] = buttons;
                2
            }
            Self::Key {
                scan,
                bytes,
                length,
            } => {
                if length > 8 {
                    return Err(Fault::Length);
                }
                b[..4].copy_from_slice(&scan.to_le_bytes());
                b[4] = length;
                b[5..5 + length as usize].copy_from_slice(&bytes[..length as usize]);
                3
            }
            Self::Focus(value) => {
                b[0] = u8::from(value);
                4
            }
            Self::Close => 5,
        };
        Ok((kind, b))
    }
    pub fn decode(kind: u8, b: &[u8; EVENT_SIZE]) -> Result<Self, Fault> {
        let event = match kind {
            1 if b[5] <= 1 && b[6] <= 1 => Self::Configure(View {
                width: u16_at(b, 0),
                height: u16_at(b, 2),
                scale: b[4],
                light: b[5] != 0,
                focused: b[6] != 0,
            }),
            2 => Self::Pointer {
                x: u16_at(b, 0),
                y: u16_at(b, 2),
                buttons: b[4],
            },
            3 if b[4] <= 8 => {
                let mut bytes = [0; 8];
                bytes[..b[4] as usize].copy_from_slice(&b[5..5 + b[4] as usize]);
                Self::Key {
                    scan: u32_at(b, 0),
                    bytes,
                    length: b[4],
                }
            }
            4 if b[0] <= 1 => Self::Focus(b[0] != 0),
            5 => Self::Close,
            _ => return Err(Fault::Record),
        };
        // Reject reserved bytes, rather than quietly accepting a future schema.
        if event.encode()?.1 != *b {
            return Err(Fault::Record);
        }

        Ok(event)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuardEvent {
    Event(Event),
    CloseRequest,
    Ping,
    Paint,
}
impl GuardEvent {
    pub fn encode(self) -> Result<(u8, [u8; EVENT_SIZE]), Fault> {
        match self {
            Self::Event(event) => event.encode(),
            Self::CloseRequest => Ok((6, [0; EVENT_SIZE])),
            Self::Ping => Ok((7, [0; EVENT_SIZE])),
            Self::Paint => Ok((8, [0; EVENT_SIZE])),
        }
    }
    pub fn decode(kind: u8, bytes: &[u8; EVENT_SIZE]) -> Result<Self, Fault> {
        match kind {
            6 if *bytes == [0; EVENT_SIZE] => Ok(Self::CloseRequest),
            7 if *bytes == [0; EVENT_SIZE] => Ok(Self::Ping),
            8 if *bytes == [0; EVENT_SIZE] => Ok(Self::Paint),
            _ => Event::decode(kind, bytes).map(Self::Event),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Box2 {
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
}
impl Box2 {
    fn validate(self, v: View) -> Result<(), Fault> {
        if self.w == 0
            || self.h == 0
            || u32::from(self.x) + u32::from(self.w) > u32::from(v.width)
            || u32::from(self.y) + u32::from(self.h) > u32::from(v.height)
        {
            return Err(Fault::Geometry);
        }
        Ok(())
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op<'a> {
    Rect(Box2, u32),
    Rounded(Box2, u32, u8),
    Line {
        x0: u16,
        y0: u16,
        x1: u16,
        y1: u16,
        color: u32,
    },
    Text {
        x: u16,
        y: u16,
        color: u32,
        size: u8,
        text: &'a str,
    },
    Tile(Box2, &'a [u8]),
    Surface(Box2),
    ScaledSurface { destination: Box2, width: u16, height: u16 },
}
pub fn text_width(text: &str, size: u8) -> u16 {
    text.len() as u16 * ((u16::from(size) * 3 + 4) / 5)
}
pub fn text_height(size: u8) -> u16 {
    u16::from(size) + (u16::from(size) + 3) / 4
}
fn text_box(x: u16, y: u16, size: u8, text: &str) -> Box2 {
    Box2 {
        x,
        y,
        w: text.len() as u16 * ((u16::from(size) * 3 + 4) / 5),
        h: text_height(size),
    }
}
fn ascii(bytes: &[u8]) -> bool {
    !bytes.is_empty() && bytes.len() <= MAX_TEXT && bytes.iter().all(|b| (32..=126).contains(b))
}

pub struct Ops<'a> {
    bytes: &'a [u8],
    at: usize,
}
impl<'a> Iterator for Ops<'a> {
    type Item = Result<Op<'a>, Fault>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.at == self.bytes.len() {
            return None;
        }
        let b = &self.bytes[self.at..];
        let parsed = (|| {
            if b.len() < 9 {
                return Err(Fault::Truncated);
            }
            let r = Box2 {
                x: u16_at(b, 1),
                y: u16_at(b, 3),
                w: u16_at(b, 5),
                h: u16_at(b, 7),
            };
            let (op, n) = match b[0] {
                1 | 2 | 6 if b.len() >= 13 => {
                    let color = u32_at(b, 9);
                    if color > 0xffffff {
                        return Err(Fault::Record);
                    }
                    if b[0] == 6 {
                        if b.len() < 14 {
                            return Err(Fault::Truncated);
                        }
                        if b[13] > 32 {
                            return Err(Fault::Geometry);
                        }
                        return Ok((Op::Rounded(r, color, b[13]), 14));
                    }
                    (
                        if b[0] == 1 {
                            Op::Rect(r, color)
                        } else {
                            Op::Line {
                                x0: r.x,
                                y0: r.y,
                                x1: r.w,
                                y1: r.h,
                                color,
                            }
                        },
                        13,
                    )
                }
                3 if b.len() >= 11 => {
                    let n = 11 + b[10] as usize;
                    if b.len() < n {
                        return Err(Fault::Truncated);
                    }
                    if !ascii(&b[11..n])
                        || !matches!(b[9], 8 | 12 | 16 | 24)
                        || u32_at(b, 5) > 0xffffff
                    {
                        return Err(Fault::Text);
                    }
                    (
                        Op::Text {
                            x: r.x,
                            y: r.y,
                            color: u32_at(b, 5),
                            size: b[9],
                            text: core::str::from_utf8(&b[11..n]).map_err(|_| Fault::Text)?,
                        },
                        n,
                    )
                }
                4 => {
                    let pixels = usize::from(r.w)
                        .checked_mul(usize::from(r.h))
                        .ok_or(Fault::Length)?;
                    if pixels == 0 || pixels > 2048 {
                        return Err(Fault::Length);
                    }
                    let n = 9 + pixels * 2;
                    if b.len() < n {
                        return Err(Fault::Truncated);
                    }
                    (Op::Tile(r, &b[9..n]), n)
                }
                5 => (Op::Surface(r), 9),
                7 if b.len() >= 13 => (
                    Op::ScaledSurface { destination: r, width: u16_at(b, 9), height: u16_at(b, 11) },
                    13,
                ),
                _ => return Err(Fault::Record),
            };
            Ok((op, n))
        })();
        Some(match parsed {
            Ok((op, n)) => {
                self.at += n;
                Ok(op)
            }
            Err(e) => {
                self.at = self.bytes.len();
                Err(e)
            }
        })
    }
}
pub struct Frame<'a> {
    pub background: u32,
    bytes: &'a [u8],
    view: View,
}

#[derive(Clone, Copy)]
pub struct Damage {
    regions: [Box2; 8],
    len: usize,
}
impl Damage {
    pub const fn new() -> Self {
        Self {
            regions: [Box2 {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            }; 8],
            len: 0,
        }
    }
    pub fn regions(&self) -> &[Box2] {
        &self.regions[..self.len]
    }
    fn add(&mut self, mut area: Box2) {
        let union = |a: Box2, b: Box2| Box2 {
            x: a.x.min(b.x),
            y: a.y.min(b.y),
            w: (a.x + a.w).max(b.x + b.w) - a.x.min(b.x),
            h: (a.y + a.h).max(b.y + b.h) - a.y.min(b.y),
        };
        let mut index = 0;
        while index < self.len {
            let old = self.regions[index];
            if area.x <= old.x + old.w
                && old.x <= area.x + area.w
                && area.y <= old.y + old.h
                && old.y <= area.y + area.h
            {
                area = union(area, old);
                self.len -= 1;
                self.regions[index] = self.regions[self.len];
                index = 0;
            } else {
                index += 1;
            }
        }
        if self.len == self.regions.len() {
            for old in self.regions() {
                area = union(area, *old);
            }
            self.len = 0;
        }
        self.regions[self.len] = area;
        self.len += 1;
    }
}

impl Op<'_> {
    fn bounds(self) -> Box2 {
        match self {
            Self::Rect(r, _) | Self::Rounded(r, _, _) | Self::Tile(r, _) | Self::Surface(r) => r,
            Self::ScaledSurface { destination, .. } => destination,
            Self::Text {
                x, y, size, text, ..
            } => text_box(x, y, size, text),
            Self::Line { x0, y0, x1, y1, .. } => Box2 {
                x: x0.min(x1),
                y: y0.min(y1),
                w: x0.max(x1) - x0.min(x1) + 1,
                h: y0.max(y1) - y0.min(y1) + 1,
            },
        }
    }
}
impl<'a> Frame<'a> {
    pub fn validate(bytes: &'a [u8], view: View) -> Result<Self, Fault> {
        view.validate()?;
        if bytes.len() < 6 || bytes.len() > MAX_FRAME {
            return Err(Fault::Length);
        }
        let frame = Self {
            background: u32_at(bytes, 0),
            bytes: &bytes[6..],
            view,
        };
        let count = u16_at(bytes, 4) as usize;
        if frame.background > 0xffffff || count > MAX_OPS {
            return Err(Fault::Capacity);
        }
        let mut actual = 0;
        for op in frame.ops() {
            actual += 1;
            if actual > count {
                return Err(Fault::Length);
            }
            match op? {
                Op::Rect(r, _) | Op::Rounded(r, _, _) | Op::Tile(r, _) => r.validate(view)?,
                Op::Surface(r) => {
                    r.validate(view)?;
                    if r.w > MAX_SURFACE || r.h > MAX_SURFACE {
                        return Err(Fault::Geometry);
                    }
                }
                Op::ScaledSurface { destination, width, height } => {
                    destination.validate(view)?;
                    SurfaceTransfer::new(width, height)?;
                }
                Op::Line { x0, y0, x1, y1, .. } => {
                    if x0 >= view.width
                        || x1 >= view.width
                        || y0 >= view.height
                        || y1 >= view.height
                    {
                        return Err(Fault::Geometry);
                    }
                }
                Op::Text {
                    x, y, size, text, ..
                } => text_box(x, y, size, text).validate(view)?,
            }
        }
        if actual != count {
            return Err(Fault::Truncated);
        }
        Ok(frame)
    }
    pub fn ops(&self) -> Ops<'a> {
        Ops {
            bytes: self.bytes,
            at: 0,
        }
    }
    pub fn validate_surface(&self, capabilities: u8, surface: Option<(u16, u16)>) -> Result<bool, Fault> {
        let mut reference = None;
        for op in self.ops() {
            let dimensions = match op? {
                Op::Surface(r) => Some((r.w, r.h)),
                Op::ScaledSurface { width, height, .. } => {
                    if capabilities & CAP_SCALED_SURFACE == 0 { return Err(Fault::Record); }
                    Some((width, height))
                }
                _ => None,
            };
            if let Some(dimensions) = dimensions {
                if reference.replace(dimensions).is_some() { return Err(Fault::Length); }
            }
        }
        if reference.is_some() && reference != surface { return Err(Fault::Geometry); }
        Ok(reference.is_some())
    }
    /// Conservative damage between validated retained lists, including erased pixels.
    pub fn damage(&self, previous: Option<&Frame<'_>>) -> Damage {
        self.damage_with_surface_update(previous, true)
    }
    /// Only a host retaining the committed pixels may pass false. A validated
    /// complete staged transfer must pass true, even when its dimensions match.
    pub fn damage_with_surface_update(
        &self,
        previous: Option<&Frame<'_>>,
        surface_updated: bool,
    ) -> Damage {
        let mut damage = Damage::new();
        let Some(previous) =
            previous.filter(|old| old.view == self.view && old.background == self.background)
        else {
            damage.add(Box2 {
                x: 0,
                y: 0,
                w: self.view.width,
                h: self.view.height,
            });
            return damage;
        };
        let mut old = previous.ops();
        let mut new = self.ops();
        loop {
            let a = old.next().map(|op| op.expect("validated previous frame"));
            let b = new.next().map(|op| op.expect("validated current frame"));
            if a.is_none() && b.is_none() {
                break;
            }
            if let (
                Some(Op::Text {
                    x,
                    y,
                    size,
                    color,
                    text: before,
                }),
                Some(Op::Text {
                    x: nx,
                    y: ny,
                    size: ns,
                    color: nc,
                    text: after,
                }),
            ) = (a, b)
            {
                if (x, y, size, color) == (nx, ny, ns, nc) {
                    let prefix = before
                        .bytes()
                        .zip(after.bytes())
                        .take_while(|(a, b)| a == b)
                        .count();
                    let end = if before.len() == after.len() {
                        before.len()
                            - before
                                .bytes()
                                .rev()
                                .zip(after.bytes().rev())
                                .take(before.len() - prefix)
                                .take_while(|(a, b)| a == b)
                                .count()
                    } else {
                        before.len().max(after.len())
                    };
                    if prefix != end {
                        let advance = (u16::from(size) * 3 + 4) / 5;
                        damage.add(Box2 {
                            x: x + prefix as u16 * advance,
                            y,
                            w: (end - prefix) as u16 * advance,
                            h: text_height(size),
                        });
                    }
                    continue;
                }
            }
            if a != b {
                for op in a.into_iter().chain(b) {
                    damage.add(op.bounds());
                }
            } else if surface_updated {
                if let Some(Op::Surface(area) | Op::ScaledSurface { destination: area, .. }) = b {
                    damage.add(area);
                }
            }
        }
        damage
    }
}

pub struct Canvas<'a> {
    bytes: &'a mut [u8],
    used: usize,
    count: usize,
    view: View,
}
impl<'a> Canvas<'a> {
    pub fn new(bytes: &'a mut [u8], view: View, background: u32) -> Result<Self, Fault> {
        view.validate()?;
        if bytes.len() < 6 || background > 0xffffff {
            return Err(Fault::Capacity);
        }
        bytes[..4].copy_from_slice(&background.to_le_bytes());
        bytes[4..6].fill(0);
        Ok(Self {
            bytes,
            used: 6,
            count: 0,
            view,
        })
    }
    pub fn push(&mut self, op: Op<'_>) -> Result<(), Fault> {
        let mut prefix = [0u8; 14];
        let mut extra: &[u8] = &[];
        let n = match op {
            Op::Rect(..) | Op::Rounded(..) | Op::Line { .. } => {
                let (tag, r, color) = match op {
                    Op::Rect(r, c) => {
                        r.validate(self.view)?;
                        (1, r, c)
                    }
                    Op::Rounded(r, c, radius) => {
                        r.validate(self.view)?;
                        if radius > 32 {
                            return Err(Fault::Geometry);
                        }
                        prefix[13] = radius;
                        (6, r, c)
                    }
                    Op::Line {
                        x0,
                        y0,
                        x1,
                        y1,
                        color,
                    } => {
                        if x0 >= self.view.width
                            || x1 >= self.view.width
                            || y0 >= self.view.height
                            || y1 >= self.view.height
                        {
                            return Err(Fault::Geometry);
                        }
                        (
                            2,
                            Box2 {
                                x: x0,
                                y: y0,
                                w: x1,
                                h: y1,
                            },
                            color,
                        )
                    }
                    _ => unreachable!(),
                };
                prefix[0] = tag;
                put_box(&mut prefix, r);
                if color > 0xffffff {
                    return Err(Fault::Record);
                }
                prefix[9..13].copy_from_slice(&color.to_le_bytes());
                if tag == 6 {
                    14
                } else {
                    13
                }
            }
            Op::Text {
                x,
                y,
                color,
                size,
                text,
            } => {
                if !ascii(text.as_bytes()) || !matches!(size, 8 | 12 | 16 | 24) || color > 0xffffff
                {
                    return Err(Fault::Text);
                }
                text_box(x, y, size, text).validate(self.view)?;
                prefix[0] = 3;
                prefix[1..3].copy_from_slice(&x.to_le_bytes());
                prefix[3..5].copy_from_slice(&y.to_le_bytes());
                prefix[5..9].copy_from_slice(&color.to_le_bytes());
                prefix[9] = size;
                prefix[10] = text.len() as u8;
                extra = text.as_bytes();
                11
            }
            Op::Tile(r, pixels) => {
                r.validate(self.view)?;
                let size = usize::from(r.w) * usize::from(r.h);
                if size > 2048 || pixels.len() != size * 2 {
                    return Err(Fault::Length);
                }
                prefix[0] = 4;
                put_box(&mut prefix, r);
                extra = pixels;
                9
            }
            Op::Surface(r) => {
                r.validate(self.view)?;
                if r.w > MAX_SURFACE || r.h > MAX_SURFACE {
                    return Err(Fault::Geometry);
                }
                prefix[0] = 5;
                put_box(&mut prefix, r);
                9
            }
            Op::ScaledSurface { destination, width, height } => {
                destination.validate(self.view)?;
                SurfaceTransfer::new(width, height)?;
                prefix[0] = 7;
                put_box(&mut prefix, destination);
                prefix[9..11].copy_from_slice(&width.to_le_bytes());
                prefix[11..13].copy_from_slice(&height.to_le_bytes());
                13
            }
        };
        let end = self.used + n + extra.len();
        if self.count == MAX_OPS || end > self.bytes.len().min(MAX_FRAME) {
            return Err(Fault::Capacity);
        }
        self.bytes[self.used..self.used + n].copy_from_slice(&prefix[..n]);
        self.bytes[self.used + n..end].copy_from_slice(extra);
        self.used = end;
        self.count += 1;
        self.bytes[4..6].copy_from_slice(&(self.count as u16).to_le_bytes());
        Ok(())
    }
    pub fn finish(self) -> &'a [u8] {
        &self.bytes[..self.used]
    }
}
fn put_box(b: &mut [u8], r: Box2) {
    for (at, value) in [(1, r.x), (3, r.y), (5, r.w), (7, r.h)] {
        b[at..at + 2].copy_from_slice(&value.to_le_bytes());
    }
}

#[cfg(feature = "native")]
pub mod client;

#[cfg(test)]
mod tests;
