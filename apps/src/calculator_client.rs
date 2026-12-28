//! Calculator's adapter to the frozen MGUI v1 SDK; no host or display ownership.
use crate::{
    calculator_frontend::{Frontend, Painter},
    wm::Rect,
};
use minik_gui::{Box2, Canvas, Event, Fault, Op, View};

#[derive(Default)]
pub struct State {
    pub frontend: Frontend,
    view: Option<View>,
    buttons: u8,
}
impl State {
    /// False means Close: exit without consuming an additional frame credit.
    pub fn event(&mut self, event: Event) -> Result<bool, Fault> {
        match event {
            Event::Close => return Ok(false),
            Event::Configure(view) => {
                view.validate()?;
                if view.width < 320 || view.height < 400 {
                    return Err(Fault::Geometry);
                }
                self.view = Some(view);
            }
            Event::Focus(focused) => {
                self.view.as_mut().ok_or(Fault::Ownership)?.focused = focused;
                self.buttons = 0;
            }
            Event::Key {
                scan,
                bytes,
                length,
            } => {
                let view = self.view.ok_or(Fault::Ownership)?;
                if length as usize > bytes.len() {
                    return Err(Fault::Length);
                }
                let scan = u16::try_from(scan).map_err(|_| Fault::Record)?;
                if view.focused {
                    self.frontend.key(scan, &bytes[..length as usize]);
                }
            }
            Event::Pointer { x, y, buttons } => {
                let view = self.view.ok_or(Fault::Ownership)?;
                if x >= view.width || y >= view.height || buttons > 7 {
                    return Err(Fault::Geometry);
                }
                if view.focused && buttons & 1 != 0 && self.buttons & 1 == 0 {
                    self.frontend.click(i32::from(x), i32::from(y), rect(view));
                }
                self.buttons = buttons;
            }
        }
        Ok(true)
    }
    pub fn view(&self) -> Result<View, Fault> {
        self.view.ok_or(Fault::Ownership)
    }
    pub fn frame<'a>(&self, bytes: &'a mut [u8]) -> Result<&'a [u8], Fault> {
        let view = self.view()?;
        let mut painter = FramePainter {
            canvas: Canvas::new(bytes, view, 0x24252b)?,
        };
        self.frontend.draw(&mut painter, rect(view))?;
        Ok(painter.canvas.finish())
    }
}
fn rect(view: View) -> Rect {
    Rect {
        x: 0,
        y: 0,
        w: i32::from(view.width),
        h: i32::from(view.height),
    }
}
fn box2(rect: Rect) -> Result<Box2, Fault> {
    Ok(Box2 {
        x: u16::try_from(rect.x).map_err(|_| Fault::Geometry)?,
        y: u16::try_from(rect.y).map_err(|_| Fault::Geometry)?,
        w: u16::try_from(rect.w).map_err(|_| Fault::Geometry)?,
        h: u16::try_from(rect.h).map_err(|_| Fault::Geometry)?,
    })
}
struct FramePainter<'a> {
    canvas: Canvas<'a>,
}
impl Painter for FramePainter<'_> {
    type Error = Fault;
    fn rect(&mut self, rect: Rect, color: u32) -> Result<(), Fault> {
        self.canvas.push(Op::Rect(box2(rect)?, color))
    }
    fn rounded(&mut self, rect: Rect, radius: i32, color: u32) -> Result<(), Fault> {
        self.canvas.push(Op::Rounded(
            box2(rect)?,
            color,
            u8::try_from(radius).map_err(|_| Fault::Geometry)?,
        ))
    }
    fn text(&mut self, x: i32, y: i32, text: &str, color: u32, size: u16) -> Result<(), Fault> {
        self.canvas.push(Op::Text {
            x: u16::try_from(x).map_err(|_| Fault::Geometry)?,
            y: u16::try_from(y).map_err(|_| Fault::Geometry)?,
            color,
            size: u8::try_from(size).map_err(|_| Fault::Text)?,
            text,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use minik_gui::{Frame, MAX_FRAME, MAX_OPS};
    fn configured() -> State {
        let mut state = State::default();
        state
            .event(Event::Configure(View {
                width: 360,
                height: 480,
                scale: 1,
                light: false,
                focused: true,
            }))
            .unwrap();
        state
    }
    fn key(state: &mut State, value: u8) {
        let mut bytes = [0; 8];
        bytes[0] = value;
        state
            .event(Event::Key {
                scan: 0,
                bytes,
                length: 1,
            })
            .unwrap();
    }
    #[test]
    fn real_sdk_frames_contain_exact_display_and_visible_errors() {
        let mut state = configured();
        let mut bytes = [0; MAX_FRAME];
        for (input, expected) in [
            (&b"0.1+0.2="[..], "0.3"),
            (&b"c2+3*4="[..], "20"),
            (&b"c200+10%="[..], "200.1"),
            (&b"c12.34\x08s"[..], "-12.3"),
            (&b"c1/3="[..], "~0.333333"),
            (&b"c1/0="[..], "Error"),
            (&b"c999999999+1="[..], "Error"),
            (&b"c1234567890"[..], "Error"),
            (&b"c0.1+0.2="[..], "0.3"),
        ] {
            for &byte in input {
                key(&mut state, byte);
            }
            let payload = state.frame(&mut bytes).unwrap();
            let frame = Frame::validate(payload, state.view().unwrap()).unwrap();
            assert!(frame.ops().count() < MAX_OPS);
            assert!(frame.ops().any(|op| matches!(op,
                Ok(Op::Text { text, size: 24, .. }) if text == expected)));
        }
        assert_eq!(state.frame(&mut [0; 32]), Err(Fault::Capacity));
    }
    #[test]
    fn configured_bounds_and_maximum_number_use_exact_sdk_text_metrics() {
        for (width, height, scale) in [(320, 400, 1), (360, 480, 2), (1280, 800, 2)] {
            let mut state = State::default();
            state
                .event(Event::Configure(View {
                    width,
                    height,
                    scale,
                    light: true,
                    focused: true,
                }))
                .unwrap();
            for &byte in b"999999999.999999" {
                key(&mut state, byte);
            }
            let mut bytes = [0; MAX_FRAME];
            let frame =
                Frame::validate(state.frame(&mut bytes).unwrap(), state.view().unwrap()).unwrap();
            assert!(frame.ops().any(|op| matches!(
                op,
                Ok(Op::Text {
                    text: "999999999.999999",
                    size: 16,
                    ..
                })
            )));
        }
        assert_eq!(
            State::default().event(Event::Configure(View {
                width: 319,
                height: 400,
                scale: 1,
                light: false,
                focused: true,
            })),
            Err(Fault::Geometry)
        );
    }
    #[test]
    fn pointer_edges_focus_and_close_preserve_client_lifetime() {
        let mut state = configured();
        for _ in 0..2 {
            state
                .event(Event::Pointer {
                    x: 53,
                    y: 245,
                    buttons: 1,
                })
                .unwrap();
        }
        assert_eq!(state.frontend.model.display().as_str(), "4");
        state
            .event(Event::Pointer {
                x: 53,
                y: 245,
                buttons: 0,
            })
            .unwrap();
        state
            .event(Event::Pointer {
                x: 53,
                y: 245,
                buttons: 1,
            })
            .unwrap();
        assert_eq!(state.frontend.model.display().as_str(), "44");
        state.event(Event::Focus(false)).unwrap();
        key(&mut state, b'9');
        assert_eq!(state.frontend.model.display().as_str(), "44");
        state.event(Event::Focus(true)).unwrap();
        key(&mut state, b'c');
        assert_eq!(state.frontend.model.display().as_str(), "0");
        assert_eq!(state.event(Event::Close), Ok(false));
        assert_eq!(
            State::default().frame(&mut [0; MAX_FRAME]),
            Err(Fault::Ownership)
        );
    }
}
