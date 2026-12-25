//! Small native window model; coordinates are signed to make edge drags safe.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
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
    pub windows: [Rect; 3],
    pub order: [usize; 3],
    pub x: i32,
    pub y: i32,
    pub buttons: u64,
    pub drag: Option<usize>,
    width: i32,
    height: i32,
}

impl Desktop {
    pub fn new(width: i32, height: i32) -> Self {
        Self {
            windows: [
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
                    x: 90,
                    y: height - 220,
                    w: 380,
                    h: 180,
                },
            ],
            order: [0, 1, 2],
            x: width / 2,
            y: height / 2,
            buttons: 0,
            drag: None,
            width,
            height,
        }
    }
    pub fn focus(&mut self, id: usize) {
        let position = self.order.iter().position(|v| *v == id).unwrap();
        self.order[position..].rotate_left(1);
    }
    pub fn move_window(&mut self, id: usize, dx: i32, dy: i32) {
        let r = &mut self.windows[id];
        r.x = (r.x + dx).clamp(0, self.width - r.w);
        r.y = (r.y + dy).clamp(36, self.height - r.h - 28);
    }
    pub fn pointer(&mut self, dx: i64, dy: i64, buttons: u64) {
        let old_x = self.x;
        let old_y = self.y;
        self.x =
            (i64::from(self.x) + dx.clamp(-256, 256)).clamp(0, i64::from(self.width - 1)) as i32;
        self.y =
            (i64::from(self.y) + dy.clamp(-256, 256)).clamp(36, i64::from(self.height - 29)) as i32;
        if buttons & 1 != 0 && self.buttons & 1 == 0 {
            self.drag = None;
            if let Some(id) = self
                .order
                .iter()
                .rev()
                .copied()
                .find(|id| self.windows[*id].contains(self.x, self.y))
            {
                self.focus(id);
                if self.y < self.windows[id].y + 28 {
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
            w: 12,
            h: 18,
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
    fn hit_focus_and_drag() {
        let mut d = Desktop::new(800, 600);
        d.x = 50;
        d.y = 75;
        d.pointer(0, 0, 1);
        assert_eq!(d.order, [1, 2, 0]);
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
        assert_eq!(d.order[2], 0);
        assert_eq!(d.drag, None);
        d.move_window(0, -10000, 10000);
        assert_eq!((d.windows[0].x, d.windows[0].y), (0, 236));
        d.pointer(i64::MAX, i64::MIN, 0);
        assert!(d.x < 640 && d.y >= 36);
    }
}
