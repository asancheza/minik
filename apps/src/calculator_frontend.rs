//! Calculator content in logical client coordinates, independent of WM and IPC.
use crate::{calculator_ui::Calculator, ui, wm::Rect};

const KEYS: [(&str, u8); 20] = [
    ("AC", b'c'),
    ("+/-", b's'),
    ("%", b'%'),
    ("/", b'/'),
    ("7", b'7'),
    ("8", b'8'),
    ("9", b'9'),
    ("*", b'*'),
    ("4", b'4'),
    ("5", b'5'),
    ("6", b'6'),
    ("-", b'-'),
    ("1", b'1'),
    ("2", b'2'),
    ("3", b'3'),
    ("+", b'+'),
    ("0", b'0'),
    (".", b'.'),
    ("Del", 8),
    ("=", b'='),
];

pub const WIDTH: i32 = 360;
pub const HEIGHT: i32 = 480;

pub trait Painter {
    type Error;
    fn rect(&mut self, rect: Rect, color: u32) -> Result<(), Self::Error>;
    fn rounded(&mut self, rect: Rect, radius: i32, color: u32) -> Result<(), Self::Error>;
    fn text(
        &mut self,
        x: i32,
        y: i32,
        text: &str,
        color: u32,
        size: u16,
    ) -> Result<(), Self::Error>;
}

#[derive(Default)]
pub struct Frontend {
    pub model: Calculator,
}
impl Frontend {
    pub fn key(&mut self, code: u16, bytes: &[u8]) -> bool {
        if code & 128 != 0 && code < 256 {
            return false;
        }
        let mut changed = false;
        for &byte in bytes {
            changed |= self.model.press(byte);
        }
        changed
    }
    fn button(r: Rect, index: usize) -> Rect {
        let w = (r.w - 32) / 4;
        let h = (r.h - 162) / 5;
        Rect {
            x: r.x + 16 + index as i32 % 4 * w,
            y: r.y + 116 + index as i32 / 4 * h,
            w: w - 6,
            h: h - 6,
        }
    }
    pub fn click(&mut self, x: i32, y: i32, r: Rect) -> bool {
        for (index, &(_, key)) in KEYS.iter().enumerate() {
            if Self::button(r, index).contains(x, y) {
                return self.key(0, &[key]);
            }
        }
        false
    }
    pub fn draw<P: Painter>(&self, painter: &mut P, r: Rect) -> Result<(), P::Error> {
        painter.rect(r, 0x24252b)?;
        painter.rounded(
            Rect {
                x: r.x + 16,
                y: r.y + 12,
                w: r.w - 38,
                h: 92,
            },
            10,
            0x16171c,
        )?;
        let display = self.model.display();
        let size = if display.as_str().len() > 13 { 16 } else { 24 };
        let width = display.as_str().len() as i32 * ui::text_advance(size);
        painter.text(
            r.x + r.w - 38 - width,
            r.y + 54,
            display.as_str(),
            if self.model.error.is_some() {
                0xffaaa1
            } else {
                0xf5f5fa
            },
            size,
        )?;
        if !self.model.pending().is_empty() {
            painter.text(r.x + 30, r.y + 22, self.model.pending(), 0xf3ab55, 16)?;
        }
        for (index, &(label, _)) in KEYS.iter().enumerate() {
            let button = Self::button(r, index);
            painter.rounded(
                button,
                10,
                if index % 4 == 3 {
                    0xca792c
                } else if index < 3 {
                    0x51535e
                } else {
                    0x363842
                },
            )?;
            painter.text(
                button.x + (button.w - label.len() as i32 * ui::text_advance(16)) / 2,
                button.y + (button.h - ui::text_height(16)) / 2,
                label,
                0xffffff,
                16,
            )?;
        }
        painter.text(r.x + 16, r.y + r.h - 44, self.model.status(), 0xc7c8d0, 12)?;
        painter.text(
            r.x + 16,
            r.y + r.h - 25,
            "Enter =   S +/-   C clear   Backspace Del",
            0xa3a5b2,
            8,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Capture {
        limit: usize,
        count: usize,
        exact_display: bool,
    }
    impl Capture {
        fn operation(&mut self) -> Result<(), &'static str> {
            if self.count == self.limit {
                return Err("frame full");
            }
            self.count += 1;
            Ok(())
        }
    }
    impl Painter for Capture {
        type Error = &'static str;
        fn rect(&mut self, _: Rect, _: u32) -> Result<(), Self::Error> {
            self.operation()
        }
        fn rounded(&mut self, _: Rect, _: i32, _: u32) -> Result<(), Self::Error> {
            self.operation()
        }
        fn text(
            &mut self,
            _: i32,
            _: i32,
            text: &str,
            _: u32,
            size: u16,
        ) -> Result<(), Self::Error> {
            self.exact_display |= text == "0.3" && size == 24;
            self.operation()
        }
    }
    #[test]
    fn renderer_preserves_display_and_propagates_frame_failure() {
        let mut frontend = Frontend::default();
        frontend.key(0, b"0.1+0.2=");
        let r = Rect {
            x: 0,
            y: 0,
            w: WIDTH,
            h: HEIGHT,
        };
        let mut capture = Capture {
            limit: 256,
            count: 0,
            exact_display: false,
        };
        assert_eq!(frontend.draw(&mut capture, r), Ok(()));
        assert!(capture.exact_display);
        capture.count = 0;
        capture.limit = 3;
        assert_eq!(frontend.draw(&mut capture, r), Err("frame full"));
    }
    #[test]
    fn client_coordinates_and_keyboard_preserve_exact_model() {
        let r = Rect {
            x: 0,
            y: 0,
            w: WIDTH,
            h: HEIGHT,
        };
        let mut frontend = Frontend::default();
        for (x, y) in [
            (53, 370),
            (135, 370),
            (53, 308),
            (299, 308),
            (53, 370),
            (135, 370),
            (135, 308),
            (299, 370),
        ] {
            assert!(frontend.click(x, y, r));
        }
        assert_eq!(frontend.model.display().as_str(), "0.3");
        assert!(!frontend.key(0x82, b"9"));
        assert!(!frontend.click(95, 310, r), "button gaps must not act");
        frontend.key(0, b"c1/0=");
        assert!(frontend.model.error.is_some());
        frontend.key(0, b"c0.1+0.2=");
        assert_eq!(frontend.model.display().as_str(), "0.3");
    }
}
