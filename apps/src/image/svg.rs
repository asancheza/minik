//! Non-executing SVG subset: filled paths, rectangles, polygons and transforms.
//! Unsupported effects, strokes, references and path commands fail explicitly.
use super::{Error, Size};

#[derive(Clone, Copy, Default, Debug, PartialEq)]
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
    fn scale_bound(self) -> f64 {
        libm::sqrt(
            self.matrix[..4]
                .iter()
                .map(|v| {
                    let v = f64::from(*v);
                    v * v
                })
                .sum(),
        )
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
    fn flag(&mut self) -> Result<bool, Error> {
        self.skip();
        let flag = match self.text.as_bytes().first() {
            Some(b'0') => false,
            Some(b'1') => true,
            _ => return Err(Error::Format),
        };
        self.text = &self.text[1..];
        Ok(flag)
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
struct Arc {
    radii: [f64; 2],
    rotation: f64,
    large: bool,
    sweep: bool,
    end: Point,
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
    fn precise(&mut self, exact: [f64; 2], pixel_scale: f64) -> Result<(), Error> {
        let point = Point {
            x: exact[0] as f32,
            y: exact[1] as f32,
        };
        let rounding = ((exact[0] - f64::from(point.x)).abs()
            + (exact[1] - f64::from(point.y)).abs())
            * pixel_scale;
        if !point.x.is_finite() || !point.y.is_finite() || rounding > 0.125 {
            return Err(Error::Capacity);
        }
        self.push(point)
    }
    fn curve(
        &mut self,
        a: Point,
        b: Point,
        end: Point,
        cubic: bool,
        pixel_scale: f64,
    ) -> Result<(), Error> {
        let pair = |p: Point| [f64::from(p.x), f64::from(p.y)];
        let start = pair(self.current);
        let (a, b, end) = (pair(a), pair(b), pair(end));
        let mut curve = if cubic {
            [start, a, b, end]
        } else {
            [
                start,
                core::array::from_fn(|i| start[i] + (a[i] - start[i]) * (2. / 3.)),
                core::array::from_fn(|i| end[i] + (a[i] - end[i]) * (2. / 3.)),
                end,
            ]
        };
        let midpoint = |a: [f64; 2], b: [f64; 2]| core::array::from_fn(|i| (a[i] + b[i]) / 2.);
        let mut pending = [[[0.; 2]; 4]; 16];
        let mut len = 0;
        let mut work = 0;
        loop {
            work += 1;
            if work > 1024 {
                return Err(Error::Capacity);
            }
            let mut error: f64 = 0.;
            for control in 1..=2 {
                let difference: f64 = (0..2)
                    .map(|i| {
                        let line = curve[0][i] + (curve[3][i] - curve[0][i]) * control as f64 / 3.;
                        (curve[control][i] - line).abs()
                    })
                    .sum();
                error = error.max(difference);
            }
            // B(t)-chord(t) has Bernstein weights whose sum is <= 3/4.
            // L1 control deviations also detect collinear reversals and cusps.
            let error = error * 0.75 * pixel_scale;
            if !error.is_finite() {
                return Err(Error::Capacity);
            }
            if error <= 0.125 {
                self.precise(curve[3], pixel_scale)?;
                if len == 0 {
                    break;
                }
                len -= 1;
                curve = pending[len];
            } else {
                if len == pending.len() {
                    return Err(Error::Capacity);
                }
                let a = midpoint(curve[0], curve[1]);
                let b = midpoint(curve[1], curve[2]);
                let c = midpoint(curve[2], curve[3]);
                let d = midpoint(a, b);
                let e = midpoint(b, c);
                let middle = midpoint(d, e);
                pending[len] = [middle, e, c, curve[3]];
                len += 1;
                curve = [curve[0], a, d, middle];
            }
        }
        Ok(())
    }
    fn arc(&mut self, arc: Arc, pixel_scale: f64) -> Result<(), Error> {
        let start = self.current;
        if start == arc.end {
            return Ok(());
        }
        let [mut rx, mut ry] = arc.radii.map(f64::abs);
        if rx == 0. || ry == 0. {
            return self.push(arc.end);
        }
        let phi = (arc.rotation % 360.) * core::f64::consts::PI / 180.;
        let (sin, cos) = (libm::sin(phi), libm::cos(phi));
        let dx = (f64::from(start.x) - f64::from(arc.end.x)) / 2.;
        let dy = (f64::from(start.y) - f64::from(arc.end.y)) / 2.;
        let x = cos * dx + sin * dy;
        let y = -sin * dx + cos * dy;
        let mut lambda = (x / rx) * (x / rx) + (y / ry) * (y / ry);
        if lambda > 1. {
            let correction = libm::sqrt(lambda);
            rx *= correction;
            ry *= correction;
            lambda = (x / rx) * (x / rx) + (y / ry) * (y / ry);
        }
        let sign = if arc.large == arc.sweep { -1. } else { 1. };
        let factor = sign * libm::sqrt(((1. - lambda) / lambda).max(0.));
        let cx = factor * rx * (y / ry);
        let cy = -factor * ry * (x / rx);
        let center_x = cos * cx - sin * cy + (f64::from(start.x) + f64::from(arc.end.x)) / 2.;
        let center_y = sin * cx + cos * cy + (f64::from(start.y) + f64::from(arc.end.y)) / 2.;
        let (ux, uy) = ((x - cx) / rx, (y - cy) / ry);
        let (vx, vy) = ((-x - cx) / rx, (-y - cy) / ry);
        let angle = libm::atan2(uy, ux);
        let mut delta = libm::atan2(ux * vy - uy * vx, ux * vx + uy * vy);
        if arc.sweep && delta < 0. {
            delta += core::f64::consts::TAU;
        } else if !arc.sweep && delta > 0. {
            delta -= core::f64::consts::TAU;
        } else if delta == 0. && arc.large {
            delta = if arc.sweep {
                core::f64::consts::TAU
            } else {
                -core::f64::consts::TAU
            };
        }
        // The ellipse's transformed second derivative is bounded by this radius.
        // Chord error <= radius * angle_step^2 / 8. Split the 0.25 pixel
        // tolerance between flattening and rounding into the shared f32 geometry.
        let radius = rx.max(ry) * pixel_scale;
        let step = if radius > 0. {
            libm::sqrt(1. / radius).min(core::f64::consts::PI / 8.)
        } else {
            core::f64::consts::PI / 8.
        };
        let count = libm::ceil(delta.abs() / step).max(1.);
        if !count.is_finite() || count > (self.points.len() - self.len) as f64 {
            return Err(Error::Capacity);
        }
        let count = count as usize;
        for index in 1..=count {
            if index == count {
                self.push(arc.end)?;
            } else {
                let t = angle + delta * index as f64 / count as f64;
                let (x, y) = (rx * libm::cos(t), ry * libm::sin(t));
                let exact_x = center_x + cos * x - sin * y;
                let exact_y = center_y + sin * x + cos * y;
                self.precise([exact_x, exact_y], pixel_scale)?;
            }
        }
        Ok(())
    }
    fn path(&mut self, text: &str, pixel_scale: f64) -> Result<(), Error> {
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
                b'A' => {
                    if self.len == 0 {
                        return Err(Error::Format);
                    }
                    let radii = [f64::from(n.number()?), f64::from(n.number()?)];
                    let rotation = f64::from(n.number()?);
                    let large = n.flag()?;
                    let sweep = n.flag()?;
                    let end = self.point(&mut n, relative)?;
                    self.arc(
                        Arc {
                            radii,
                            rotation,
                            large,
                            sweep,
                            end,
                        },
                        pixel_scale,
                    )?;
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
                    self.curve(a, b, end, cubic, pixel_scale)?;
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
                        // Bit 24 is the browser's fully transparent foreground marker.
                        state.filled = value != "none"
                            && !(value == "currentColor" && current_color == 1 << 24);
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
                "path" => shape.path(data, state.scale_bound())?,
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
    fn transparent_css_current_color_does_not_turn_into_opaque_black() {
        let mut pixels = [255; 4 * 4 * 4];
        rasterize(
            "<svg viewBox='0 0 4 4'><path fill='currentColor' d='M0 0h4v4H0z'/></svg>",
            Size {
                width: 4,
                height: 4,
            },
            &mut pixels,
            1 << 24,
        )
        .unwrap();
        assert!(pixels.iter().all(|&pixel| pixel == 0));
    }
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
            "<svg viewBox=\"0 0 4 4\"><path d=\"M0 0A2 2 0 2 0 4 4\"/></svg>",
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
    #[test]
    fn arcs_follow_analytic_sweep_rotation_and_large_arc_geometry() {
        let mut upper = Shape::new();
        upper.path("M0 10 A10 10 0 0 1 20 10", 1.).unwrap();
        let mut relative = Shape::new();
        relative.path("M0 10 a10 10 0 0 1 20 0", 1.).unwrap();
        assert_eq!(upper.len, relative.len);
        assert_eq!(&upper.points[..upper.len], &relative.points[..relative.len]);
        assert!(upper.points[..upper.len - 1].iter().all(|p| p.y <= 10.0001));
        let mut lower = Shape::new();
        lower.path("M0 10 A10 10 0 0 0 20 10", 1.).unwrap();
        assert!(lower.points[..lower.len - 1].iter().all(|p| p.y >= 9.9999));
        assert!(lower.points[..lower.len].iter().any(|p| p.y > 19.));

        let mut rotated = Shape::new();
        rotated.path("M0 10 A10 5 90 0 1 0 -10", 1.).unwrap();
        for p in &rotated.points[..rotated.len - 1] {
            let ellipse = (p.x / 5.) * (p.x / 5.) + (p.y / 10.) * (p.y / 10.);
            assert!((ellipse - 1.).abs() < 0.0001, "{p:?}");
            assert!(p.x <= 0.0001);
        }
        let mut small = Shape::new();
        small.path("M10 0 A10 10 0 0 1 0 10", 1.).unwrap();
        let mut large = Shape::new();
        large.path("M10 0 A10 10 0 1 1 0 10", 1.).unwrap();
        assert!(large.len > small.len);
        assert!(small.points[..small.len]
            .iter()
            .all(|p| p.x <= 10.0001 && p.y <= 10.0001));
        assert!(large.points[..large.len].iter().any(|p| p.x > 19.));
        assert!(large.points[..large.len].iter().any(|p| p.y > 19.));
    }
    #[test]
    fn arc_radii_correction_degeneracy_and_pixel_error_are_real() {
        let mut corrected = Shape::new();
        corrected.push(Point { x: 0., y: 10. }).unwrap();
        corrected
            .arc(
                Arc {
                    radii: [2., 2.],
                    rotation: 0.,
                    large: false,
                    sweep: true,
                    end: Point { x: 20., y: 10. },
                },
                1.,
            )
            .unwrap();
        for pair in corrected.points[..corrected.len].windows(2) {
            let x = (pair[0].x + pair[1].x) / 2. - 10.;
            let y = (pair[0].y + pair[1].y) / 2. - 10.;
            let error = 10. - libm::sqrt(f64::from(x * x + y * y));
            assert!((0.0..=0.25001).contains(&error), "{error}");
        }
        for scale in [4., 100.] {
            let mut scaled = Shape::new();
            scaled.path("M0 10 A2 2 0 0 1 20 10", scale).unwrap();
            for pair in scaled.points[..scaled.len - 1].windows(2) {
                let x = (f64::from(pair[0].x) + f64::from(pair[1].x)) / 2. - 10.;
                let y = (f64::from(pair[0].y) + f64::from(pair[1].y)) / 2. - 10.;
                let error = (10. - libm::sqrt(x * x + y * y)).abs() * scale;
                assert!(error <= 0.25, "scale={scale} error={error}");
            }
        }
        let mut negative = Shape::new();
        negative.push(Point { x: 0., y: 10. }).unwrap();
        negative
            .arc(
                Arc {
                    radii: [-2., -2.],
                    rotation: 360.,
                    large: false,
                    sweep: true,
                    end: Point { x: 20., y: 10. },
                },
                1.,
            )
            .unwrap();
        assert_eq!(
            &corrected.points[..corrected.len],
            &negative.points[..negative.len]
        );
        let mut degenerate = Shape::new();
        degenerate
            .path("M1 2 A0 10 30 0 1 3 4 A10 10 0 1 1 3 4", 1.)
            .unwrap();
        assert_eq!(degenerate.len, 3);
        assert_eq!(degenerate.points[1], Point { x: 3., y: 4. });
        let mut compact = Shape::new();
        compact.path("M0 10 A10 10 0 0120 10", 1.).unwrap();
        assert_eq!(
            &corrected.points[..corrected.len],
            &compact.points[..compact.len - 1]
        );
    }
    #[test]
    fn arc_flags_truncation_and_capacity_fail_without_unbounded_work() {
        for path in [
            "A1 1 0 0 1 2 2",
            "M0 0 A1 1 0 2 1 2 2",
            "M0 0 A1 1 0 -1 0 2 2",
            "M0 0 A1 1 0 0 .5 2 2",
            "M0 0 A1 1 0 0 1 2",
            "M0 0 A1 1 NaN 0 1 2 2",
        ] {
            assert_eq!(Shape::new().path(path, 1.), Err(Error::Format), "{path}");
        }
        let mut shape = Shape::new();
        assert_eq!(
            shape.path("M-1000000 0 A1000000 1000000 0 1 1 1000000 0", 1.),
            Err(Error::Capacity)
        );
        assert!(shape.len <= 512);
        assert_eq!(
            Shape::new().path("M1000000 0 A.2 .2 0 0 1 1000000 .4", 10.),
            Err(Error::Capacity)
        );
    }
    #[test]
    fn elliptical_arc_pixels_match_an_independent_circle_interior() {
        let mut pixels = [0; 32 * 32 * 4];
        rasterize("<svg viewBox='0 0 32 32'><path fill='#f00' d='M16 4 A12 12 0 1 1 16 28 A12 12 0 1 1 16 4z'/></svg>",
            Size{width:32,height:32},&mut pixels,0).unwrap();
        for y in 0..32 {
            for x in 0..32 {
                let dx = x as f32 + 0.5 - 16.;
                let dy = y as f32 + 0.5 - 16.;
                let distance = dx * dx + dy * dy;
                let p = &pixels[(y * 32 + x) * 4..][..4];
                if distance < 11.5 * 11.5 {
                    assert_eq!(p, &[255, 0, 0, 255]);
                }
                if distance > 12. * 12. {
                    assert_eq!(p, &[0, 0, 0, 0]);
                }
            }
        }
    }
    #[test]
    fn adaptive_beziers_keep_transformed_analytic_error_below_quarter_pixel() {
        for (path, cubic) in [("M0 0 Q16 32 32 0", false), ("M0 0 C0 32 32 32 32 0", true)] {
            for scale in [1., 4., 100.] {
                let mut shape = Shape::new();
                shape.path(path, scale).unwrap();
                assert_eq!(shape.points[shape.len - 2], Point { x: 32., y: 0. });
                for i in 0..=1000 {
                    let t = i as f64 / 1000.;
                    let u = 1. - t;
                    let p = if cubic {
                        [32. * (3. * u * t * t + t * t * t), 96. * u * t]
                    } else {
                        [32. * t, 64. * u * t]
                    };
                    let error = shape.points[..shape.len - 1]
                        .windows(2)
                        .map(|pair| {
                            let a = [f64::from(pair[0].x), f64::from(pair[0].y)];
                            let d = [f64::from(pair[1].x) - a[0], f64::from(pair[1].y) - a[1]];
                            let length = d[0] * d[0] + d[1] * d[1];
                            let t = if length == 0. {
                                0.
                            } else {
                                (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / length)
                                    .clamp(0., 1.)
                            };
                            let x = p[0] - a[0] - t * d[0];
                            let y = p[1] - a[1] - t * d[1];
                            libm::sqrt(x * x + y * y) * scale
                        })
                        .fold(f64::INFINITY, f64::min);
                    assert!(error <= 0.25, "cubic={cubic} scale={scale} error={error}");
                }
            }
        }
    }
    #[test]
    fn adaptive_beziers_preserve_small_compound_paths_reversals_and_smooth_controls() {
        let text = std::format!("M0 0{}z", "c.2 .2 .6 .2 1 0".repeat(40));
        let mut small = Shape::new();
        small.path(&text, 1.).unwrap();
        assert!(small.len < 200, "{}", small.len);
        let mut reversal = Shape::new();
        reversal.path("M0 0 C1000 0 -1000 0 0 0", 1.).unwrap();
        assert!(reversal.points[..reversal.len].iter().any(|p| p.x > 280.));
        assert!(reversal.points[..reversal.len].iter().any(|p| p.x < -280.));
        for (smooth, explicit) in [
            (
                "M0 0 C1 2 3 4 5 6 S7 8 9 10",
                "M0 0 C1 2 3 4 5 6 C7 8 7 8 9 10",
            ),
            ("M0 0 Q2 4 4 0 T8 0", "M0 0 Q2 4 4 0 Q6 -4 8 0"),
        ] {
            let mut a = Shape::new();
            let mut b = Shape::new();
            a.path(smooth, 4.).unwrap();
            b.path(explicit, 4.).unwrap();
            assert_eq!(&a.points[..a.len], &b.points[..b.len]);
        }
    }
    #[test]
    fn adaptive_beziers_reject_geometry_or_precision_that_exceeds_fixed_bounds() {
        for path in [
            "M0 0 C0 1000000 1000000 1000000 1000000 0",
            "M0 0 Q500000 1000000 1000000 0",
        ] {
            let mut shape = Shape::new();
            assert_eq!(shape.path(path, 1.), Err(Error::Capacity));
            assert!(shape.len <= 512);
        }
        assert_eq!(
            Shape::new().path("M1000000 0 Q1000000.25 .2 1000000 .4", 10.),
            Err(Error::Capacity)
        );
    }
}
