//! Small UTF-8 inputs and clipped presentation for the frozen ASCII-only SDK.
use minik_gui::{Box2, Canvas, Fault, Op, View};

#[derive(Clone)]
pub struct Input<const N: usize> {
    bytes: [u8; N],
    len: usize,
}
impl<const N: usize> Default for Input<N> {
    fn default() -> Self {
        Self {
            bytes: [0; N],
            len: 0,
        }
    }
}
impl<const N: usize> Input<N> {
    pub fn text(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).expect("validated input")
    }
    pub fn set(&mut self, text: &str) -> Result<(), &'static str> {
        if text.len() > N {
            return Err("Input capacity exceeded");
        }
        self.bytes[..text.len()].copy_from_slice(text.as_bytes());
        self.len = text.len();
        Ok(())
    }
    pub fn append(&mut self, text: &str) -> Result<(), &'static str> {
        if self.len + text.len() > N {
            return Err("Input capacity exceeded");
        }
        self.bytes[self.len..self.len + text.len()].copy_from_slice(text.as_bytes());
        self.len += text.len();
        Ok(())
    }
    pub fn backspace(&mut self) {
        if let Some((at, _)) = self.text().char_indices().next_back() {
            self.len = at;
        }
    }
}
impl<const N: usize> core::fmt::Write for Input<N> {
    fn write_str(&mut self, value: &str) -> core::fmt::Result {
        self.append(value).map_err(|_| core::fmt::Error)
    }
}
pub fn rect(
    canvas: &mut Canvas<'_>,
    x: u16,
    y: u16,
    w: u16,
    h: u16,
    color: u32,
) -> Result<(), Fault> {
    canvas.push(Op::Rect(Box2 { x, y, w, h }, color))
}
pub fn control(
    canvas: &mut Canvas<'_>,
    x: u16,
    y: u16,
    w: u16,
    h: u16,
    selected: bool,
) -> Result<(), Fault> {
    canvas.push(Op::Rounded(Box2 { x, y, w, h }, 0xc7c7cc, 5))?;
    canvas.push(Op::Rounded(
        Box2 {
            x: x + 1,
            y: y + 1,
            w: w - 2,
            h: h - 2,
        },
        if selected { 0xffffff } else { 0xe9e9ed },
        4,
    ))
}
pub fn text(
    canvas: &mut Canvas<'_>,
    view: View,
    x: u16,
    y: u16,
    value: &str,
    color: u32,
    size: u8,
) -> Result<(), Fault> {
    let advance = (u16::from(size) * 3 + 4) / 5;
    let height = minik_gui::text_height(size);
    if x >= view.width || y + height > view.height {
        return Ok(());
    }
    let max = usize::from((view.width - x) / advance).min(minik_gui::MAX_TEXT);
    let mut bytes = [0; minik_gui::MAX_TEXT];
    let mut n = 0;
    for ch in value.chars().take(max) {
        bytes[n] = if ch.is_ascii() && !ch.is_ascii_control() {
            ch as u8
        } else {
            b'?'
        };
        n += 1;
    }
    if n == 0 {
        return Ok(());
    }
    canvas.push(Op::Text {
        x,
        y,
        color,
        size,
        text: core::str::from_utf8(&bytes[..n]).map_err(|_| Fault::Text)?,
    })
}

#[derive(Clone, Copy)]
pub enum Icon {
    Document,
    Sheet,
    New,
    Folder,
    Save,
    Import,
    Export,
    Undo,
    Redo,
    Close,
    Search,
    Replace,
    Copy,
    Paste,
    Cut,
    Eraser,
}

pub fn icon(
    canvas: &mut Canvas<'_>,
    view: View,
    x: u16,
    y: u16,
    icon: Icon,
    color: u32,
) -> Result<(), Fault> {
    if x + 20 > view.width || y + 20 > view.height {
        return Ok(());
    }
    let line = |canvas: &mut Canvas<'_>, p: [u16; 4], ink| {
        canvas.push(Op::Line {
            x0: x + p[0],
            y0: y + p[1],
            x1: x + p[2],
            y1: y + p[3],
            color: ink,
        })
    };
    match icon {
        Icon::Document | Icon::Sheet => {
            rect(canvas, x + 2, y, 15, 20, color)?;
            for row in [6, 12] {
                line(canvas, [5, row, 14, row], 0xffffff)?;
            }
            if matches!(icon, Icon::Sheet) {
                for col in [8, 12] {
                    line(canvas, [col, 4, col, 16], 0xffffff)?;
                }
            } else {
                rect(canvas, x + 12, y, 5, 4, 0xd1d1d6)?;
            }
        }
        Icon::New => {
            rect(canvas, x + 2, y + 1, 14, 18, color)?;
            rect(canvas, x + 4, y + 3, 10, 14, 0xf2f2f2)?;
            line(canvas, [6, 10, 12, 10], color)?;
            line(canvas, [9, 7, 9, 13], color)?;
        }
        Icon::Folder => {
            rect(canvas, x + 1, y + 6, 18, 12, color)?;
            rect(canvas, x + 2, y + 3, 8, 4, color)?;
        }
        Icon::Save => {
            rect(canvas, x + 2, y + 1, 16, 18, color)?;
            rect(canvas, x + 5, y + 2, 8, 5, 0xf2f2f2)?;
            rect(canvas, x + 5, y + 11, 10, 6, 0xf2f2f2)?;
        }
        Icon::Import | Icon::Export => {
            let (tip, tail, wing) = if matches!(icon, Icon::Import) {
                (14, 2, 9)
            } else {
                (2, 14, 7)
            };
            for p in [
                [10, tail, 10, tip],
                [5, wing, 10, tip],
                [15, wing, 10, tip],
                [2, 18, 18, 18],
            ] {
                line(canvas, p, color)?;
            }
        }
        Icon::Undo | Icon::Redo => {
            let mirror = matches!(icon, Icon::Redo);
            for mut p in [
                [3, 6, 16, 6],
                [16, 6, 16, 15],
                [10, 15, 16, 15],
                [3, 6, 8, 1],
                [3, 6, 8, 11],
            ] {
                if mirror {
                    p[0] = 19 - p[0];
                    p[2] = 19 - p[2];
                }
                line(canvas, p, color)?;
            }
        }
        Icon::Close => {
            line(canvas, [4, 4, 15, 15], color)?;
            line(canvas, [4, 15, 15, 4], color)?;
        }
        Icon::Search | Icon::Replace => {
            canvas.push(Op::Rounded(
                Box2 {
                    x: x + 1,
                    y: y + 1,
                    w: 13,
                    h: 13,
                },
                color,
                6,
            ))?;
            canvas.push(Op::Rounded(
                Box2 {
                    x: x + 3,
                    y: y + 3,
                    w: 9,
                    h: 9,
                },
                0xf2f2f2,
                4,
            ))?;
            line(canvas, [12, 12, 18, 18], color)?;
            if matches!(icon, Icon::Replace) {
                line(canvas, [4, 7, 10, 7], color)?;
                line(canvas, [8, 5, 10, 7], color)?;
            }
        }
        Icon::Copy => {
            rect(canvas, x + 2, y + 1, 12, 15, color)?;
            rect(canvas, x + 6, y + 5, 12, 15, color)?;
            rect(canvas, x + 8, y + 7, 8, 11, 0xf2f2f2)?;
        }
        Icon::Paste => {
            rect(canvas, x + 3, y + 3, 14, 17, color)?;
            rect(canvas, x + 5, y + 6, 10, 12, 0xf2f2f2)?;
            rect(canvas, x + 7, y + 1, 6, 5, color)?;
        }
        Icon::Cut => {
            for col in [1, 11] {
                canvas.push(Op::Rounded(
                    Box2 {
                        x: x + col,
                        y: y + 13,
                        w: 6,
                        h: 6,
                    },
                    color,
                    3,
                ))?;
            }
            line(canvas, [4, 14, 15, 1], color)?;
            line(canvas, [14, 14, 3, 1], color)?;
        }
        Icon::Eraser => {
            for p in [
                [2, 11, 11, 2],
                [11, 2, 18, 9],
                [18, 9, 9, 18],
                [2, 11, 9, 18],
            ] {
                line(canvas, p, color)?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inputs_preserve_unicode_and_reject_overflow_transactionally() {
        let mut input = Input::<5>::default();
        input.append("aé").unwrap();
        assert_eq!(input.append("漢"), Err("Input capacity exceeded"));
        assert_eq!(input.text(), "aé");
        input.backspace();
        assert_eq!(input.text(), "a");
    }
    #[test]
    fn substitution_is_presentation_only_and_frames_are_bounded() {
        let view = View {
            width: 320,
            height: 400,
            scale: 1,
            focused: true,
            light: false,
        };
        let mut buffer = [0; 8192];
        let mut canvas = Canvas::new(&mut buffer, view, 0).unwrap();
        text(&mut canvas, view, 300, 20, "éab", 0xffffff, 12).unwrap();
        let frame = minik_gui::Frame::validate(canvas.finish(), view).unwrap();
        assert!(frame
            .ops()
            .any(|op| matches!(op, Ok(Op::Text { text: "?a", .. }))));
    }
}
