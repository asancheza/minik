use crate::messages::{Delivery, Fault, Model, Text, NAME};
use minik_gui::{Box2, Canvas, Event, Op, View};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Action {
    None,
    Save,
    Send,
    Retry,
    Local,
    Peer,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Chat,
    Peers,
    Local,
    Add,
}
pub struct State {
    pub view: View,
    pub page: Page,
    pub input: Text<96>,
    pub status: Text<96>,
    pub scroll: usize,
    buttons: u8,
}
impl State {
    pub const fn new() -> Self {
        Self {
            view: View {
                width: 360,
                height: 480,
                scale: 1,
                light: true,
                focused: true,
            },
            page: Page::Chat,
            input: Text::EMPTY,
            status: Text::EMPTY,
            scroll: 0,
            buttons: 0,
        }
    }
    pub fn event(&mut self, event: Event, model: &mut Model) -> Result<Action, Fault> {
        let mut action = Action::None;
        match event {
            Event::Configure(v) => {
                if v.width < 320 || v.height < 400 {
                    return Err(Fault::Bounds);
                }
                self.view = v;
            }
            Event::Focus(f) => self.view.focused = f,
            Event::Close => (),
            Event::Pointer { x, y, buttons } => {
                let click = buttons & 1 != 0 && self.buttons & 1 == 0;
                self.buttons = buttons;
                if click {
                    if y >= 4 && y < 34 {
                        if x >= 8 && x < 100 {
                            self.page = Page::Chat;
                        } else if x >= 108 && x < 204 {
                            self.page = Page::Peers;
                        } else if x >= 214 && x < 312 {
                            self.page = Page::Local;
                        }
                    } else if self.page == Page::Chat
                        && model.count == 0
                        && x >= 12
                        && x < self.view.width - 12
                        && y >= 246
                        && y < 282
                    {
                        self.page = Page::Local;
                        self.input.len = 0;
                    } else if self.page == Page::Peers {
                        if x >= 8
                            && x < self.view.width - 8
                            && y >= 70
                            && y < 70 + model.count as u16 * 44
                            && (y - 70) % 44 < 38
                        {
                            model.selected = ((y - 70) / 44) as usize;
                            self.page = Page::Chat;
                            self.scroll = 0;
                            action = Action::Save;
                        } else if x >= 12 && x < self.view.width - 12 && y >= 280 && y < 320 {
                            self.page = Page::Add;
                            self.input.len = 0;
                        }
                    } else if x >= 8
                        && x < self.view.width - 8
                        && y >= self.view.height - 40
                        && y < self.view.height - 10
                    {
                        action = match self.page {
                            Page::Chat if x < 96 => Action::Send,
                            Page::Chat if x >= 104 && x < 184 => Action::Retry,
                            Page::Chat if x >= 192 => {
                                self.scroll = self.scroll.saturating_sub(4);
                                Action::None
                            }
                            Page::Chat => Action::None,
                            Page::Local => Action::Local,
                            Page::Add => Action::Peer,
                            Page::Peers => Action::None,
                        };
                    } else if self.page == Page::Chat
                        && x >= self.view.width - 76
                        && x < self.view.width - 12
                        && y >= 62
                        && y < 94
                    {
                        self.scroll = self.scroll.saturating_add(4).min(model.used * 20);
                    }
                }
            }
            Event::Key {
                scan,
                bytes,
                length,
            } => {
                if scan == 0x49 {
                    self.scroll = self.scroll.saturating_add(4).min(model.used * 20);
                } else if scan == 0x51 {
                    self.scroll = self.scroll.saturating_sub(4);
                } else if self.page != Page::Peers {
                    let target = if self.page == Page::Chat {
                        &mut model.draft
                    } else {
                        // Settings have a distinct, smaller bounded editor.
                        if scan == 14 {
                            self.input.backspace();
                            return Ok(Action::None);
                        }
                        if scan == 28 {
                            return Ok(if self.page == Page::Local {
                                Action::Local
                            } else {
                                Action::Peer
                            });
                        }
                        let s = core::str::from_utf8(&bytes[..length as usize])
                            .map_err(|_| Fault::Utf8)?;
                        self.input.append(s)?;
                        return Ok(Action::None);
                    };
                    if scan == 14 {
                        target.backspace();
                        action = Action::Save;
                    } else if scan == 28 {
                        action = Action::Send;
                    } else if length != 0 {
                        target.append(
                            core::str::from_utf8(&bytes[..length as usize])
                                .map_err(|_| Fault::Utf8)?,
                        )?;
                        action = Action::Save;
                    }
                }
            }
        }
        Ok(action)
    }
    pub fn render<'a>(&self, m: &Model, bytes: &'a mut [u8]) -> Result<&'a [u8], minik_gui::Fault> {
        let v = self.view;
        let p = Palette::new(v.light);
        let mut c = Canvas::new(bytes, v, p.background)?;
        c.push(Op::Rect(
            Box2 {
                x: 0,
                y: 0,
                w: v.width,
                h: 56,
            },
            p.card,
        ))?;
        for (x, w, label, active) in [
            (8, 92, "Chat", self.page == Page::Chat),
            (
                108,
                96,
                "Peers",
                matches!(self.page, Page::Peers | Page::Add),
            ),
            (214, 98, "Setup", self.page == Page::Local),
        ] {
            button(
                &mut c,
                Box2 { x, y: 4, w, h: 30 },
                label,
                if active { p.selected } else { p.card },
                if active { p.link } else { p.muted },
            )?;
        }
        text(&mut c, 12, 38, "LOCAL NETWORK / UNENCRYPTED", p.warning)?;
        c.push(Op::Rect(
            Box2 {
                x: 0,
                y: 55,
                w: v.width,
                h: 1,
            },
            p.border,
        ))?;
        let bottom = v.height - 112;
        match self.page {
            Page::Chat => {
                if m.count == 0 {
                    c.push(Op::Rounded(
                        Box2 {
                            x: 12,
                            y: 118,
                            w: v.width - 24,
                            h: 116,
                        },
                        p.card,
                        10,
                    ))?;
                    button(
                        &mut c,
                        Box2 {
                            x: v.width / 2 - 16,
                            y: 132,
                            w: 32,
                            h: 32,
                        },
                        "M",
                        p.selected,
                        p.link,
                    )?;
                    text(&mut c, v.width / 2 - 72, 180, "Your conversations", p.text)?;
                    text(&mut c, 24, 204, "Set up, then connect a Minik.", p.muted)?;
                    button(
                        &mut c,
                        Box2 {
                            x: 12,
                            y: 246,
                            w: v.width - 24,
                            h: 36,
                        },
                        "Set up identity",
                        p.accent,
                        0xffffff,
                    )?;
                } else {
                    c.push(Op::Rounded(
                        Box2 {
                            x: 12,
                            y: 62,
                            w: 32,
                            h: 32,
                        },
                        p.selected,
                        16,
                    ))?;
                    fallback(&mut c, 24, 70, m.peers[m.selected].name.as_str(), 1, p.link)?;
                    fallback(
                        &mut c,
                        54,
                        64,
                        m.peers[m.selected].name.as_str(),
                        ((v.width - 140) / 8).min(NAME as u16) as usize,
                        p.text,
                    )?;
                    text(&mut c, 54, 84, "Unverified peer", p.muted)?;
                    button(
                        &mut c,
                        Box2 {
                            x: v.width - 76,
                            y: 62,
                            w: 64,
                            h: 32,
                        },
                        "Earlier",
                        p.card,
                        p.muted,
                    )?;
                    let node = m.peers[m.selected].node;
                    let columns = ((v.width - 68) / 8).min(40) as usize;
                    let visible = ((bottom - 104) / 20) as usize;
                    let total: usize = m.history[..m.used]
                        .iter()
                        .filter(|r| r.peer == node)
                        .map(|r| 1 + wrapped_lines(r.text.as_str(), columns))
                        .sum();
                    let start = total.saturating_sub(visible + self.scroll);
                    let mut line = 0;
                    let mut painted = 0;
                    for r in m.history[..m.used].iter().filter(|r| r.peer == node) {
                        let own = r.delivery != Delivery::Incoming;
                        let label = match r.delivery {
                            Delivery::Incoming => "Peer / received",
                            Delivery::Pending => "You / pending delivery",
                            Delivery::Delivered => "You / saved by peer",
                            Delivery::Failed => "You / failed - Retry",
                        };
                        if line >= start && painted < visible {
                            text(
                                &mut c,
                                if own { 32 } else { 12 },
                                104 + painted as u16 * 20,
                                label,
                                if r.delivery == Delivery::Failed {
                                    p.warning
                                } else {
                                    p.muted
                                },
                            )?;
                            painted += 1;
                        }
                        line += 1;
                        let first = line.max(start);
                        let end =
                            (line + wrapped_lines(r.text.as_str(), columns)).min(start + visible);
                        if first < end {
                            c.push(Op::Rounded(
                                Box2 {
                                    x: if own { 32 } else { 12 },
                                    y: 102 + (first - start) as u16 * 20,
                                    w: v.width - 48,
                                    h: (end - first) as u16 * 20 + 4,
                                },
                                if own { p.accent } else { p.card },
                                6,
                            ))?;
                        }
                        let mut iter = r.text.as_str().chars().peekable();
                        while iter.peek().is_some() {
                            let mut chunk = Text::<96>::EMPTY;
                            for _ in 0..columns {
                                match iter.next() {
                                    Some('\n') => break,
                                    Some(ch) => {
                                        chunk.bytes[chunk.len] =
                                            if ch.is_ascii_graphic() || ch == ' ' {
                                                ch as u8
                                            } else {
                                                b'?'
                                            };
                                        chunk.len += 1;
                                    }
                                    None => break,
                                }
                            }
                            if line >= start && painted < visible {
                                let y = 104 + painted as u16 * 20;
                                if chunk.len != 0 {
                                    text(
                                        &mut c,
                                        if own { 36 } else { 16 },
                                        y,
                                        chunk.as_str(),
                                        if own { 0xffffff } else { p.text },
                                    )?;
                                }
                                painted += 1;
                            }
                            line += 1;
                        }
                    }
                }
                c.push(Op::Rounded(
                    Box2 {
                        x: 8,
                        y: bottom,
                        w: v.width - 16,
                        h: 52,
                    },
                    p.border,
                    8,
                ))?;
                c.push(Op::Rounded(
                    Box2 {
                        x: 9,
                        y: bottom + 1,
                        w: v.width - 18,
                        h: 50,
                    },
                    p.card,
                    7,
                ))?;
                if m.draft.len == 0 {
                    text(&mut c, 12, bottom + 4, "Write a message...", p.muted)?;
                } else {
                    preview(
                        &mut c,
                        12,
                        bottom + 4,
                        m.draft.as_str(),
                        ((v.width - 30) / 8).min(40) as usize,
                        p.text,
                    )?;
                }
                button(
                    &mut c,
                    Box2 {
                        x: 8,
                        y: v.height - 40,
                        w: 88,
                        h: 30,
                    },
                    "Send",
                    p.accent,
                    0xffffff,
                )?;
                button(
                    &mut c,
                    Box2 {
                        x: 104,
                        y: v.height - 40,
                        w: 80,
                        h: 30,
                    },
                    "Retry",
                    p.card,
                    p.link,
                )?;
                button(
                    &mut c,
                    Box2 {
                        x: 192,
                        y: v.height - 40,
                        w: v.width - 200,
                        h: 30,
                    },
                    "Latest",
                    p.card,
                    p.muted,
                )?;
            }
            Page::Peers => {
                for (i, peer) in m.peers[..m.count].iter().enumerate() {
                    let y = 70 + i as u16 * 44;
                    c.push(Op::Rounded(
                        Box2 {
                            x: 8,
                            y,
                            w: v.width - 16,
                            h: 38,
                        },
                        if i == m.selected { p.selected } else { p.card },
                        8,
                    ))?;
                    c.push(Op::Rounded(
                        Box2 {
                            x: 16,
                            y: y + 5,
                            w: 28,
                            h: 28,
                        },
                        p.accent,
                        14,
                    ))?;
                    fallback(&mut c, 26, y + 11, peer.name.as_str(), 1, 0xffffff)?;
                    fallback(
                        &mut c,
                        54,
                        y + 4,
                        peer.name.as_str(),
                        ((v.width - 72) / 8).min(NAME as u16) as usize,
                        p.text,
                    )?;
                    let last = m.history[..m.used]
                        .iter()
                        .rev()
                        .find(|r| r.peer == peer.node);
                    text(
                        &mut c,
                        54,
                        y + 20,
                        match last.map(|r| r.delivery) {
                            None => "No messages yet",
                            Some(Delivery::Incoming) => "Received message",
                            Some(Delivery::Pending) => "Pending delivery",
                            Some(Delivery::Delivered) => "Saved by peer",
                            Some(Delivery::Failed) => "Delivery failed - Retry",
                        },
                        p.muted,
                    )?;
                }
                button(
                    &mut c,
                    Box2 {
                        x: 12,
                        y: 280,
                        w: v.width - 24,
                        h: 40,
                    },
                    "Add peer (up to 4)",
                    p.accent,
                    0xffffff,
                )?;
            }
            Page::Local | Page::Add => {
                text(
                    &mut c,
                    12,
                    76,
                    if self.page == Page::Local {
                        "Your identity"
                    } else {
                        "Add a Minik peer"
                    },
                    p.text,
                )?;
                text(
                    &mut c,
                    12,
                    100,
                    if self.page == Page::Local {
                        "ID PORT NAME"
                    } else {
                        "ID IPv4 PORT NAME"
                    },
                    p.muted,
                )?;
                c.push(Op::Rounded(
                    Box2 {
                        x: 8,
                        y: 126,
                        w: v.width - 16,
                        h: 52,
                    },
                    p.card,
                    8,
                ))?;
                if self.input.len == 0 {
                    text(
                        &mut c,
                        12,
                        132,
                        if self.page == Page::Local {
                            "1 4040 Alice"
                        } else {
                            "2 10.0.2.2 4402 Bob"
                        },
                        p.muted,
                    )?;
                } else {
                    preview(
                        &mut c,
                        12,
                        132,
                        self.input.as_str(),
                        ((v.width - 30) / 8).min(40) as usize,
                        p.text,
                    )?;
                }
                text(&mut c, 12, 196, "IDs must differ.", p.muted)?;
                text(
                    &mut c,
                    12,
                    220,
                    "Display names are not verified.",
                    p.warning,
                )?;
                button(
                    &mut c,
                    Box2 {
                        x: 8,
                        y: v.height - 40,
                        w: v.width - 16,
                        h: 30,
                    },
                    "Save (or Enter)",
                    p.accent,
                    0xffffff,
                )?;
            }
        }
        fallback(
            &mut c,
            12,
            v.height - 58,
            if self.status.len == 0 {
                "Enter to send / PgUp-PgDn to scroll"
            } else {
                self.status.as_str()
            },
            ((v.width - 24) / 8).min(39) as usize,
            p.muted,
        )?;
        Ok(c.finish())
    }
}
struct Palette {
    background: u32,
    card: u32,
    selected: u32,
    accent: u32,
    link: u32,
    text: u32,
    muted: u32,
    border: u32,
    warning: u32,
}
impl Palette {
    fn new(light: bool) -> Self {
        if light {
            Self {
                background: 0xf6f8fc,
                card: 0xffffff,
                selected: 0xeaf0ff,
                accent: 0x2563eb,
                link: 0x2563eb,
                text: 0x152238,
                muted: 0x627086,
                border: 0xdce3ee,
                warning: 0xa64226,
            }
        } else {
            Self {
                background: 0x111827,
                card: 0x1f2937,
                selected: 0x1e3a5f,
                accent: 0x2563eb,
                link: 0x93c5fd,
                text: 0xf1f5f9,
                muted: 0x94a3b8,
                border: 0x334155,
                warning: 0xfbad78,
            }
        }
    }
}
fn button(
    c: &mut Canvas<'_>,
    bounds: Box2,
    label: &str,
    background: u32,
    color: u32,
) -> Result<(), minik_gui::Fault> {
    c.push(Op::Rounded(bounds, background, 8))?;
    // The native 12px font occupies a 16-row glyph cell.
    text(
        c,
        bounds.x + 8,
        bounds.y + (bounds.h - 16) / 2,
        label,
        color,
    )
}
fn preview(
    c: &mut Canvas<'_>,
    x: u16,
    y: u16,
    s: &str,
    columns: usize,
    color: u32,
) -> Result<(), minik_gui::Fault> {
    let mut chars = s.chars().peekable();
    for row in 0..2 {
        if chars.peek().is_none() {
            break;
        }
        let mut line = Text::<96>::EMPTY;
        for _ in 0..columns {
            match chars.next() {
                Some('\n') | None => break,
                Some(ch) => {
                    line.bytes[line.len] = if ch.is_ascii_graphic() || ch == ' ' {
                        ch as u8
                    } else {
                        b'?'
                    };
                    line.len += 1;
                }
            }
        }
        text(c, x, y + row * 20, line.as_str(), color)?;
    }
    Ok(())
}
fn text(c: &mut Canvas<'_>, x: u16, y: u16, s: &str, color: u32) -> Result<(), minik_gui::Fault> {
    if s.is_empty() {
        return Ok(());
    }
    c.push(Op::Text {
        x,
        y,
        color,
        size: 12,
        text: s,
    })
}
fn fallback(
    c: &mut Canvas<'_>,
    x: u16,
    y: u16,
    s: &str,
    columns: usize,
    color: u32,
) -> Result<(), minik_gui::Fault> {
    let mut b = Text::<96>::EMPTY;
    for ch in s.chars().take(columns) {
        let byte = if ch.is_ascii_graphic() || ch == ' ' {
            ch as u8
        } else {
            b'?'
        };
        b.bytes[b.len] = byte;
        b.len += 1;
    }
    text(c, x, y, b.as_str(), color)
}
fn wrapped_lines(s: &str, columns: usize) -> usize {
    let mut lines = 0;
    let mut used = 0;
    for ch in s.chars() {
        if used == 0 {
            lines += 1;
        }
        used += 1;
        if ch == '\n' || used == columns {
            used = 0;
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    #[test]
    fn native_frame_bounds_and_fallback() {
        let mut m = std::boxed::Box::<Model>::new_uninit();
        let mut m = unsafe {
            Model::init(m.as_mut_ptr());
            m.assume_init()
        };
        let mut s = State::new();
        let mut b = [0; minik_gui::MAX_FRAME];
        for scale in [1, 2] {
            for (width, height) in [(320, 400), (360, 480), (640, 480), (1280, 800)] {
                s.view.width = width;
                s.view.height = height;
                s.view.scale = scale;
                m.draft.set("synthetic \u{1f30d}").unwrap();
                for light in [true, false] {
                    s.view.light = light;
                    for page in [Page::Chat, Page::Peers, Page::Local, Page::Add] {
                        s.page = page;
                        let f = s.render(&m, &mut b).unwrap();
                        minik_gui::Frame::validate(f, s.view).unwrap();
                    }
                }
            }
        }
    }
    #[test]
    fn controls_match_visible_hit_regions() {
        let mut m = std::boxed::Box::<Model>::new_uninit();
        let mut m = unsafe {
            Model::init(m.as_mut_ptr());
            m.assume_init()
        };
        let mut s = State::new();
        fn click(s: &mut State, m: &mut Model, x: u16, y: u16) -> Action {
            let action = s.event(Event::Pointer { x, y, buttons: 1 }, m).unwrap();
            s.event(Event::Pointer { x, y, buttons: 0 }, m).unwrap();
            action
        }
        click(&mut s, &mut m, 240, 40);
        assert!(s.page == Page::Chat);
        click(&mut s, &mut m, 32, 258);
        assert!(s.page == Page::Local);
        let mut name = Text::EMPTY;
        name.set("Peer").unwrap();
        m.add_peer(crate::messages::Peer {
            node: 2,
            ip: [10, 0, 2, 2],
            port: 4040,
            name,
        })
        .unwrap();
        m.receive(2, 1, "first\nsecond").unwrap();
        click(&mut s, &mut m, 120, 20);
        assert!(s.page == Page::Peers);
        click(&mut s, &mut m, 32, 110);
        assert!(s.page == Page::Peers);
        assert!(click(&mut s, &mut m, 32, 80) == Action::Save);
        assert!(s.page == Page::Chat);
        click(&mut s, &mut m, 30, 80);
        assert_eq!(s.scroll, 0);
        click(&mut s, &mut m, 300, 80);
        assert_eq!(s.scroll, 4);
        assert!(click(&mut s, &mut m, 100, 455) == Action::None);
        assert!(click(&mut s, &mut m, 125, 438) == Action::None);
        assert!(click(&mut s, &mut m, 125, 455) == Action::Retry);
        click(&mut s, &mut m, 240, 455);
        assert_eq!(s.scroll, 0);
    }
    #[test]
    fn composer_previews_two_lines_without_changing_draft() {
        let mut m = std::boxed::Box::<Model>::new_uninit();
        let mut m = unsafe {
            Model::init(m.as_mut_ptr());
            m.assume_init()
        };
        m.draft.set("first\nsecond \u{1f30d}").unwrap();
        let s = State::new();
        let mut b = [0; minik_gui::MAX_FRAME];
        let f = s.render(&m, &mut b).unwrap();
        minik_gui::Frame::validate(f, s.view).unwrap();
        assert!(f.windows(8).any(|v| v == b"second ?"));
        assert_eq!(m.draft.as_str(), "first\nsecond \u{1f30d}");
    }
    #[test]
    fn full_history_wrapping_stays_within_frame_capacity() {
        let mut m = std::boxed::Box::<Model>::new_uninit();
        let mut m = unsafe {
            Model::init(m.as_mut_ptr());
            m.assume_init()
        };
        let mut name = Text::EMPTY;
        name.set("Peer").unwrap();
        m.add_peer(crate::messages::Peer {
            node: 2,
            ip: [10, 0, 2, 2],
            port: 4040,
            name,
        })
        .unwrap();
        let body = "\u{00f1}".repeat(256);
        for id in 1..=crate::messages::HISTORY as u64 {
            m.receive(2, id, &body).unwrap();
        }
        let mut s = State::new();
        let mut b = [0; minik_gui::MAX_FRAME];
        for scroll in [0, 4, 100, 1000] {
            s.scroll = scroll;
            let f = s.render(&m, &mut b).unwrap();
            minik_gui::Frame::validate(f, s.view).unwrap();
            assert!(f.windows(4).any(|v| v == b"????"));
        }
    }
}
