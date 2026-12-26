//! Non-executing SVG subset: filled paths, rectangles, polygons and transforms.
//! Unsupported effects, strokes, references and path commands fail explicitly.
use super::{Error, Size};

#[derive(Clone, Copy, Default)]
struct Point {
    x: f32,
    y: f32,
}
#[derive(Clone, Copy)]
struct State {
    matrix: [f32; 6],
    color: u32,
    opacity: u8,
    evenodd: bool,
    filled: bool,
}
impl State {
    const ROOT: Self = Self {
        matrix: [1., 0., 0., 1., 0., 0.],
        color: 0,
        opacity: 255,
        evenodd: false,
        filled: true,
    };
    fn point(self, p: Point) -> Point {
        let m = self.matrix;
        Point {
            x: m[0] * p.x + m[2] * p.y + m[4],
            y: m[1] * p.x + m[3] * p.y + m[5],
        }
    }
    fn transform(&mut self, b: [f32; 6]) {
        let a = self.matrix;
        self.matrix = [
            a[0] * b[0] + a[2] * b[1],
            a[1] * b[0] + a[3] * b[1],
            a[0] * b[2] + a[2] * b[3],
            a[1] * b[2] + a[3] * b[3],
            a[0] * b[4] + a[2] * b[5] + a[4],
            a[1] * b[4] + a[3] * b[5] + a[5],
        ];
    }
}
struct Numbers<'a> {
    text: &'a str,
}
impl<'a> Numbers<'a> {
    fn new(text: &'a str) -> Self {
        Self { text }
    }
    fn skip(&mut self) {
        self.text = self
            .text
            .trim_start_matches(|c: char| c.is_ascii_whitespace() || c == ',');
    }
    fn number(&mut self) -> Result<f32, Error> {
        self.skip();
        let bytes = self.text.as_bytes();
        let mut i = usize::from(bytes.first().is_some_and(|b| *b == b'-' || *b == b'+'));
        let mut digits = 0;
        while bytes.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
            digits += 1;
        }
        if bytes.get(i) == Some(&b'.') {
            i += 1;
            while bytes.get(i).is_some_and(u8::is_ascii_digit) {
                i += 1;
                digits += 1;
            }
        }
        if digits == 0 {
            return Err(Error::Format);
        }
        if matches!(bytes.get(i), Some(b'e' | b'E')) {
            i += 1;
            if matches!(bytes.get(i), Some(b'-' | b'+')) {
                i += 1;
            }
            let start = i;
            while bytes.get(i).is_some_and(u8::is_ascii_digit) {
                i += 1;
            }
            if i == start {
                return Err(Error::Format);
            }
        }
        let value = self.text[..i].parse::<f32>().map_err(|_| Error::Format)?;
        self.text = &self.text[i..];
        if !value.is_finite() || value.abs() > 1_000_000. {
            return Err(Error::Capacity);
        }
        Ok(value)
    }
    fn pair(&mut self) -> Result<Point, Error> {
        Ok(Point {
            x: self.number()?,
            y: self.number()?,
        })
    }
}
fn numeric(s: &str) -> Result<f32, Error> {
    let mut n = Numbers::new(s.strip_suffix("px").unwrap_or(s));
    let v = n.number()?;
    n.skip();
    if !n.text.is_empty() {
        return Err(Error::Format);
    }
    Ok(v)
}
fn positive_ceil(value: f32) -> u32 {
    let value = value.max(0.);
    let integer = value as u32;
    integer.saturating_add(u32::from(value > integer as f32))
}
fn color(s: &str, current: u32) -> Result<u32, Error> {
    if s == "currentColor" {
        return Ok(current);
    }
    if let Some(hex) = s.strip_prefix('#') {
        let n = u32::from_str_radix(hex, 16).map_err(|_| Error::Format)?;
        return match hex.len() {
            6 => Ok(n),
            3 => Ok(((n >> 8) * 17 << 16) | ((n >> 4 & 15) * 17 << 8) | (n & 15) * 17),
            _ => Err(Error::Format),
        };
    }
    match s {
        "black" => Ok(0),
        "white" => Ok(0xffffff),
        "red" => Ok(0xff0000),
        "blue" => Ok(0x0000ff),
        "green" => Ok(0x008000),
        _ => Err(Error::Format),
    }
}
fn transform(state: &mut State, text: &str) -> Result<(), Error> {
    let mut text = text.trim();
    let mut count = 0;
    while !text.is_empty() {
        count += 1;
        if count > 16 {
            return Err(Error::Capacity);
        }
        let (name, rest) = text.split_once('(').ok_or(Error::Format)?;
        let (args, rest) = rest.split_once(')').ok_or(Error::Format)?;
        let mut n = Numbers::new(args);
        let mut matrix = State::ROOT.matrix;
        match name.trim() {
            "matrix" => {
                for v in &mut matrix {
                    *v = n.number()?;
                }
            }
            "translate" => {
                matrix[4] = n.number()?;
                n.skip();
                if !n.text.is_empty() {
                    matrix[5] = n.number()?;
                }
            }
            "scale" => {
                matrix[0] = n.number()?;
                n.skip();
                matrix[3] = if n.text.is_empty() {
                    matrix[0]
                } else {
                    n.number()?
                };
            }
            _ => return Err(Error::Format),
        }
        n.skip();
        if !n.text.is_empty() {
            return Err(Error::Format);
        }
        state.transform(matrix);
        if state
            .matrix
            .iter()
            .any(|v| !v.is_finite() || v.abs() > 1_000_000.)
        {
            return Err(Error::Capacity);
        }
        text = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == ',');
    }
    Ok(())
}
struct Shape {
    points: [Point; 512],
    ends: [bool; 512],
    len: usize,
    current: Point,
    start: Point,
    control: Point,
    command: u8,
}
impl Shape {
    fn new() -> Self {
        Self {
            points: [Point::default(); 512],
            ends: [false; 512],
            len: 0,
            current: Point::default(),
            start: Point::default(),
            control: Point::default(),
            command: 0,
        }
    }
    fn push(&mut self, p: Point) -> Result<(), Error> {
        if self.len == 512 {
            return Err(Error::Capacity);
        }
        self.points[self.len] = p;
        self.len += 1;
        self.current = p;
        Ok(())
    }
    fn close(&mut self) -> Result<(), Error> {
        if self.len > 0 {
            self.push(self.start)?;
            self.ends[self.len - 1] = true;
        }
        Ok(())
    }
    fn point(&self, n: &mut Numbers<'_>, relative: bool) -> Result<Point, Error> {
        let p = n.pair()?;
        Ok(if relative {
            Point {
                x: p.x + self.current.x,
                y: p.y + self.current.y,
            }
        } else {
            p
        })
    }
    fn path(&mut self, text: &str) -> Result<(), Error> {
        let mut n = Numbers::new(text);
        let mut command = 0;
        let mut operations = 0;
        loop {
            n.skip();
            if n.text.is_empty() {
                break;
            }
            operations += 1;
            if operations > 512 {
                return Err(Error::Capacity);
            }
            if n.text.as_bytes()[0].is_ascii_alphabetic() {
                command = n.text.as_bytes()[0];
                n.text = &n.text[1..];
            }
            let relative = command.is_ascii_lowercase();
            let upper = command.to_ascii_uppercase();
            match upper {
                b'M' => {
                    let p = self.point(&mut n, relative)?;
                    self.close()?;
                    self.push(p)?;
                    self.start = p;
                    command = if relative { b'l' } else { b'L' };
                }
                b'L' => {
                    let p = self.point(&mut n, relative)?;
                    self.push(p)?;
                }
                b'H' => {
                    let x = n.number()? + if relative { self.current.x } else { 0. };
                    self.push(Point {
                        x,
                        y: self.current.y,
                    })?;
                }
                b'V' => {
                    let y = n.number()? + if relative { self.current.y } else { 0. };
                    self.push(Point {
                        x: self.current.x,
                        y,
                    })?;
                }
                b'C' | b'S' | b'Q' | b'T' => {
                    let start = self.current;
                    let cubic = upper == b'C' || upper == b'S';
                    let smooth = upper == b'S' || upper == b'T';
                    let reflect = if (cubic && matches!(self.command, b'C' | b'S'))
                        || (!cubic && matches!(self.command, b'Q' | b'T'))
                    {
                        Point {
                            x: 2. * start.x - self.control.x,
                            y: 2. * start.y - self.control.y,
                        }
                    } else {
                        start
                    };
                    let a = if smooth {
                        reflect
                    } else {
                        self.point(&mut n, relative)?
                    };
                    let b = if cubic {
                        self.point(&mut n, relative)?
                    } else {
                        a
                    };
                    let end = self.point(&mut n, relative)?;
                    for i in 1..=16 {
                        let t = i as f32 / 16.;
                        let u = 1. - t;
                        let p = if cubic {
                            Point {
                                x: u * u * u * start.x
                                    + 3. * u * u * t * a.x
                                    + 3. * u * t * t * b.x
                                    + t * t * t * end.x,
                                y: u * u * u * start.y
                                    + 3. * u * u * t * a.y
                                    + 3. * u * t * t * b.y
                                    + t * t * t * end.y,
                            }
                        } else {
                            Point {
                                x: u * u * start.x + 2. * u * t * a.x + t * t * end.x,
                                y: u * u * start.y + 2. * u * t * a.y + t * t * end.y,
                            }
                        };
                        self.push(p)?;
                    }
                    self.control = b;
                }
                b'Z' => {
                    self.close()?;
                    command = 0;
                }
                _ => return Err(Error::Format),
            }
            self.command = upper;
        }
        self.close()
    }
    fn paint(
        &self,
        state: State,
        size: Size,
        output: &mut [u8],
        work: &mut usize,
    ) -> Result<(), Error> {
        if state.opacity == 0 || !state.filled {
            return Ok(());
        }
        let mut crosses = [(0f32, 0i32); 512];
        for y in 0..size.height {
            *work += self.len;
            if *work > 4 * 1024 * 1024 {
                return Err(Error::Capacity);
            }
            let line = y as f32 + 0.5;
            let mut count = 0;
            for i in 1..self.len {
                if self.ends[i - 1] {
                    continue;
                }
                let a = state.point(self.points[i - 1]);
                let b = state.point(self.points[i]);
                if (a.y <= line && b.y > line) || (b.y <= line && a.y > line) {
                    crosses[count] = (
                        a.x + (line - a.y) * (b.x - a.x) / (b.y - a.y),
                        if b.y > a.y { 1 } else { -1 },
                    );
                    count += 1;
                }
            }
            crosses[..count].sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
            let mut winding = 0;
            let mut previous = 0f32;
            for &(x, delta) in &crosses[..count] {
                if if state.evenodd {
                    winding & 1 != 0
                } else {
                    winding != 0
                } {
                    let left = positive_ceil(previous - 0.5).min(size.width);
                    let right = positive_ceil(x - 0.5).min(size.width);
                    *work += right.saturating_sub(left) as usize;
                    if *work > 4 * 1024 * 1024 {
                        return Err(Error::Capacity);
                    }
                    for x in left..right {
                        let p =
                            &mut output[(y as usize * size.width as usize + x as usize) * 4..][..4];
                        let alpha = state.opacity as u32;
                        let old = p[3] as u32;
                        let combined = alpha + old * (255 - alpha) / 255;
                        for (i, shift) in [16, 8, 0].into_iter().enumerate() {
                            p[i] = (((state.color >> shift & 255) * alpha
                                + p[i] as u32 * old * (255 - alpha) / 255)
                                / combined) as u8;
                        }
                        p[3] = combined as u8;
                    }
                }
                previous = x;
                winding += delta;
            }
        }
        Ok(())
    }
}
pub fn rasterize(
    text: &str,
    size: Size,
    output: &mut [u8],
    current_color: u32,
) -> Result<Size, Error> {
    let pixels = size.pixels()?;
    if text.len() > 32 * 1024 || output.len() < pixels * 4 {
        return Err(Error::Capacity);
    }
    output[..pixels * 4].fill(0);
    let mut stack = [State::ROOT; 16];
    let mut tags = [""; 16];
    let mut depth = 0;
    let mut text = text;
    let mut root = false;
    let mut natural = size;
    let mut work = 0;
    let mut shapes = 0;
    while !text.is_empty() {
        text = text.trim_start();
        if text.is_empty() {
            break;
        }
        let start = text.find('<').ok_or(Error::Format)?;
        if !text[..start].trim().is_empty() {
            return Err(Error::Format);
        }
        text = &text[start + 1..];
        let end = text.find('>').ok_or(Error::Format)?;
        let tag = text[..end].trim();
        text = &text[end + 1..];
        if tag.starts_with('?') {
            continue;
        }
        if let Some(name) = tag.strip_prefix('/') {
            if depth == 0 || tags[depth - 1] != name.trim() {
                return Err(Error::Format);
            }
            depth -= 1;
            continue;
        }
        let self_close = tag.ends_with('/');
        let tag = tag.trim_end_matches('/').trim();
        let at = tag.find(char::is_whitespace).unwrap_or(tag.len());
        let name = &tag[..at];
        if root && depth == 0 {
            return Err(Error::Format);
        }
        if !matches!(name, "svg" | "g" | "path" | "rect" | "polygon" | "polyline") {
            return Err(Error::Format);
        }
        if !root && name != "svg" {
            return Err(Error::Format);
        }
        let mut state = if depth == 0 {
            State::ROOT
        } else {
            stack[depth - 1]
        };
        let mut data = "";
        let mut points = "";
        let mut x = 0.;
        let mut y = 0.;
        let mut w = 0.;
        let mut h = 0.;
        let mut view = "";
        let mut unsupported = false;
        let mut opacity = 1.;
        crate::engine::attributes(tag[at..].as_bytes(), |key, value| {
            let key = core::str::from_utf8(key).map_err(|_| crate::engine::Error::Html)?;
            let value = core::str::from_utf8(value).map_err(|_| crate::engine::Error::Html)?;
            let result: Result<(), Error> = (|| {
                match key {
                    "d" => data = value,
                    "points" => points = value,
                    "viewBox" => view = value,
                    "x" => x = numeric(value)?,
                    "y" => y = numeric(value)?,
                    "width" => w = numeric(value)?,
                    "height" => h = numeric(value)?,
                    "fill" => {
                        state.filled = value != "none";
                        if state.filled {
                            state.color = color(value, current_color)?;
                        }
                    }
                    "fill-opacity" => {
                        let alpha = numeric(value)?;
                        if !(0.0..=1.0).contains(&alpha) {
                            return Err(Error::Format);
                        }
                        state.opacity = (255. * alpha) as u8;
                    }
                    "opacity" if name != "svg" && name != "g" => {
                        opacity = numeric(value)?;
                        if !(0.0..=1.0).contains(&opacity) {
                            return Err(Error::Format);
                        }
                    }
                    "fill-rule" => {
                        state.evenodd = match value {
                            "evenodd" => true,
                            "nonzero" => false,
                            _ => return Err(Error::Format),
                        };
                    }
                    "transform" => transform(&mut state, value)?,
                    "stroke" if value == "none" => {}
                    "id" | "class" | "xmlns" | "version" | "role" | "aria-hidden" | "focusable" => {
                    }
                    "preserveAspectRatio" if value == "xMidYMid meet" => {}
                    _ if key.starts_with("aria-") || key.starts_with("data-") => {}
                    _ => unsupported = true,
                };
                Ok(())
            })();
            if result.is_err() {
                unsupported = true;
            }
            Ok(())
        })
        .map_err(|_| Error::Format)?;
        if unsupported {
            return Err(Error::Format);
        }
        state.opacity = (state.opacity as f32 * opacity) as u8;
        if name == "svg" {
            if root {
                return Err(Error::Format);
            }
            root = true;
            let mut n = Numbers::new(view);
            let (vx, vy, vw, vh) = if view.is_empty() {
                (0., 0., w, h)
            } else {
                (n.number()?, n.number()?, n.number()?, n.number()?)
            };
            n.skip();
            if !n.text.is_empty() || vw <= 0. || vh <= 0. {
                return Err(Error::Format);
            }
            natural = Size {
                width: positive_ceil(vw).max(1),
                height: positive_ceil(vh).max(1),
            };
            let scale = (size.width as f32 / vw).min(size.height as f32 / vh);
            state.transform([
                scale,
                0.,
                0.,
                scale,
                (size.width as f32 - vw * scale) / 2. - vx * scale,
                (size.height as f32 - vh * scale) / 2. - vy * scale,
            ]);
        } else if name != "g" {
            shapes += 1;
            if shapes > 64 {
                return Err(Error::Capacity);
            }
            let mut shape = Shape::new();
            match name {
                "path" => shape.path(data)?,
                "rect" => {
                    if w <= 0. || h <= 0. {
                        return Err(Error::Format);
                    }
                    shape.start = Point { x, y };
                    shape.push(Point { x, y })?;
                    shape.push(Point { x: x + w, y })?;
                    shape.push(Point { x: x + w, y: y + h })?;
                    shape.push(Point { x, y: y + h })?;
                    shape.close()?;
                }
                _ => {
                    let mut n = Numbers::new(points);
                    shape.start = n.pair()?;
                    shape.push(shape.start)?;
                    loop {
                        n.skip();
                        if n.text.is_empty() {
                            break;
                        }
                        shape.push(n.pair()?)?;
                    }
                    shape.close()?;
                }
            }
            shape.paint(state, size, output, &mut work)?;
        }
        if !self_close {
            if depth == stack.len() {
                return Err(Error::Capacity);
            }
            stack[depth] = state;
            tags[depth] = name;
            depth += 1;
        }
    }
    if !root || depth != 0 {
        return Err(Error::Format);
    }
    Ok(natural)
}
#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    #[test]
    fn actual_path_pixels_and_viewbox() {
        let mut pixels = [0; 8 * 8 * 4];
        let natural = rasterize(
            "<svg viewBox=\"0 0 4 4\"><path fill=\"#f00\" d=\"M0 0h4v4H0z\"/></svg>",
            Size {
                width: 8,
                height: 8,
            },
            &mut pixels,
            0,
        )
        .unwrap();
        assert_eq!(
            natural,
            Size {
                width: 4,
                height: 4
            }
        );
        assert!(pixels.chunks_exact(4).all(|p| p == [255, 0, 0, 255]));
        rasterize("<svg viewBox=\"0 0 8 8\"><g transform=\"translate(2,2)\"><rect width=\"2\" height=\"2\"/></g></svg>",
            Size{width:8,height:8},&mut pixels,0).unwrap();
        assert_eq!(pixels[(2 * 8 + 2) * 4 + 3], 255);
        assert_eq!(pixels[3], 0);
    }
    #[test]
    fn unsupported_svg_does_not_claim_success() {
        let mut pixels = [0; 64];
        for source in [
            "<svg viewBox=\"0 0 4 4\"><image href=\"file:///etc/a\"/></svg>",
            "<svg viewBox=\"0 0 4 4\"><path d=\"M0 0A2 2 0 0 0 4 4\"/></svg>",
            "<svg viewBox=\"0 0 4 4\"><path filter=\"url(#a)\" d=\"M0 0L4 4Z\"/></svg>",
        ] {
            assert_eq!(
                rasterize(
                    source,
                    Size {
                        width: 4,
                        height: 4
                    },
                    &mut pixels,
                    0
                ),
                Err(Error::Format)
            );
        }
    }
    #[test]
    fn inherited_no_fill_holes_and_work_budget_are_enforced() {
        let mut pixels = [0; 8 * 8 * 4];
        rasterize("<svg viewBox='0 0 8 8' fill='none'><path fill='#f00' fill-rule='evenodd' d='M0 0h8v8H0z M2 2h4v4H2z'/></svg>",
                Size{width:8,height:8},&mut pixels,0).unwrap();
        assert_eq!(&pixels[..4], &[255, 0, 0, 255]);
        assert_eq!(pixels[(3 * 8 + 3) * 4 + 3], 0);
        assert_eq!(
            rasterize(
                "<svg viewBox='0 0 8 8'/><path d='M0 0h8v8H0z'/>",
                Size {
                    width: 8,
                    height: 8
                },
                &mut pixels,
                0
            ),
            Err(Error::Format)
        );
        let source = std::format!(
            "<svg viewBox='0 0 8 8'><path d='M0 0{}'/></svg>",
            "L1 1".repeat(600)
        );
        assert_eq!(
            rasterize(
                &source,
                Size {
                    width: 8,
                    height: 8
                },
                &mut pixels,
                0
            ),
            Err(Error::Capacity)
        );
    }
}
