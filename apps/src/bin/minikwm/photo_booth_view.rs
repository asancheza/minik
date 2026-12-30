use super::{Rect, Row};
use minik_apps::{
    desktop::Text,
    photo_booth::{native::Client, HEIGHT, WIDTH},
};

pub struct PhotoBooth {
    client: Client,
    field: u8,
    entry: Text<64>,
    replace: bool,
    now: u64,
}
impl PhotoBooth {
    pub fn new() -> Self {
        Self {
            client: Client::new(),
            field: 0,
            entry: Text::default(),
            replace: false,
            now: 0,
        }
    }
    pub fn modal(&self) -> bool {
        self.field != 0
    }
    pub fn close(&mut self) -> bool {
        if self.client.saving() {
            return false;
        }
        self.client.stop();
        true
    }
    pub fn key(&mut self, key: u16, bytes: &[u8]) {
        if key < 256 && key & 128 != 0 {
            return;
        }
        if self.field != 0 {
            match bytes {
                b"\x1b" => self.field = 0,
                b"\r" => {
                    if self.field == 1 {
                        self.client.endpoint = self.entry.clone();
                    } else {
                        self.client.token = self.entry.clone();
                    }
                    self.entry.set("").unwrap();
                    self.field = 0;
                }
                b"\x08" | b"\x7f" => {
                    self.entry.pop();
                    self.replace = false;
                }
                _ => {
                    for &byte in bytes {
                        if (32..127).contains(&byte) {
                            if self.replace {
                                self.entry.set("").unwrap();
                                self.replace = false;
                            }
                            if !self.entry.push(byte) {
                                // The entry is bounded; input is rejected visibly, never truncated and accepted.
                                self.client.status.set("Input full: maximum 64 characters. Backspace edits; Esc cancels.").unwrap();
                            }
                        }
                    }
                }
            }
            return;
        }
        match bytes {
            b"e" | b"E" => self.edit(1),
            b"p" | b"P" => self.edit(2),
            b"r" | b"R" => self.client.start(),
            b"s" | b"S" | b"\x1b" => self.client.stop(),
            b" " => self.client.capture(self.now),
            _ => (),
        }
    }
    fn edit(&mut self, field: u8) {
        if self.client.saving() {
            return;
        }
        self.client.stop();
        self.field = field;
        self.entry = if field == 1 {
            self.client.endpoint.clone()
        } else {
            Text::default()
        };
        self.replace = true;
    }
    pub fn service(&mut self, now: u64, visible: bool) {
        self.now = now;
        self.client.service(now, visible);
    }
    pub fn take_dirty(&mut self) -> bool {
        self.client.take_dirty()
    }
    pub fn wake_deadline(&self, visible: bool) -> u64 {
        self.client.wake_deadline(visible)
    }
    pub fn click(&mut self, x: i32, y: i32, r: Rect) {
        if self.field != 0 {
            return;
        }
        for (index, _) in LABELS.iter().enumerate() {
            if button(r, index).contains(x, y) {
                match index {
                    0 => self.edit(1),
                    1 => self.edit(2),
                    2 => self.client.start(),
                    3 => self.client.stop(),
                    4 => self.client.capture(self.now),
                    _ => (),
                }
                break;
            }
        }
    }
    pub fn draw(&self, row: &mut Row<'_>, r: Rect) {
        row.rect(r, 0x171b23);
        for (i, label) in LABELS.iter().enumerate() {
            let b = button(r, i);
            row.rounded(b, 5, if i == 4 { 0x933b54 } else { 0x303a49 }, 255);
            row.small_text(b.x + 7, b.y + 10, label, 0xf6f7fa);
        }
        let mut endpoint = Text::<160>::default();
        use core::fmt::Write;
        write!(
            endpoint,
            "{} | TLS minik-camera.local | CA /data/camera-ca.der",
            self.client.endpoint.as_str()
        )
        .unwrap();
        row.small_text(r.x + 14, r.y + 88, endpoint.as_str(), 0xb9c9de);
        let area = Rect {
            x: r.x + 14,
            y: r.y + 108,
            w: (r.w - 28).max(1),
            h: (r.h - 192).max(1),
        };
        row.rect(area, 0x080c12);
        if let Some(rgba) = self.client.rgba(self.now) {
            let width = area.w.min(area.h * WIDTH as i32 / HEIGHT as i32).max(1);
            let height = width * HEIGHT as i32 / WIDTH as i32;
            let left = area.x + (area.w - width) / 2;
            let top = area.y + (area.h - height) / 2;
            if row.y >= top && row.y < top + height {
                let sy = ((row.y - top) as usize * HEIGHT / height as usize).min(HEIGHT - 1);
                for x in 0..width {
                    let sx = (x as usize * WIDTH / width as usize).min(WIDTH - 1);
                    let at = (sy * WIDTH + sx) * 4;
                    let color = (u32::from(rgba[at]) << 16)
                        | (u32::from(rgba[at + 1]) << 8)
                        | u32::from(rgba[at + 2]);
                    row.rect(
                        Rect {
                            x: left + x,
                            y: row.y,
                            w: 1,
                            h: 1,
                        },
                        color,
                    );
                }
            }
        } else {
            row.text(area.x + 14, area.y + 24, "No fresh camera frame", 0xbbc5d2);
            row.small_text(
                area.x + 14,
                area.y + 52,
                "Camera off / waiting / expired. No demo image is a real capture.",
                0x8d9db3,
            );
        }
        row.small_text(r.x + 14, r.y + r.h - 70,
            if self.client.running() { "PREVIEW OPT-IN ACTIVE | No microphone | Companion Stop releases Mac camera" }
            else { "PREVIEW OFF | Start only by user | No microphone, calls, video or automatic photo saves" },
            if self.client.running() { 0x81dca9 } else { 0xb9c9de });
        for (i, line) in self
            .client
            .status
            .as_str()
            .as_bytes()
            .chunks(((r.w - 28) / 6).max(1) as usize)
            .take(3)
            .enumerate()
        {
            row.small_text(
                r.x + 14,
                r.y + r.h - 52 + i as i32 * 13,
                core::str::from_utf8(line).expect("ASCII status"),
                0xe7d6c6,
            );
        }
        if self.field != 0 {
            let dialog = Rect {
                x: r.x + 10,
                y: r.y + 104,
                w: r.w - 20,
                h: 104,
            };
            row.rect(dialog, 0x313d50);
            row.text(
                dialog.x + 10,
                dialog.y + 10,
                if self.field == 1 {
                    "Local IPv4:port (E)"
                } else {
                    "Pair token from companion (P)"
                },
                0xf4f7ff,
            );
            let mut hidden = Text::<64>::default();
            for _ in self.entry.as_str().bytes() {
                hidden.push(b'*');
            }
            row.small_text(
                dialog.x + 10,
                dialog.y + 44,
                if self.field == 1 {
                    self.entry.as_str()
                } else {
                    hidden.as_str()
                },
                0xffffff,
            );
            row.small_text(
                dialog.x + 10,
                dialog.y + 72,
                "Enter applies | Esc cancels | memory only; never saved in preferences",
                0xc3cddd,
            );
        }
    }
}
const LABELS: [&str; 5] = ["Addr E", "Pair P", "Run R", "Stop S", "Photo"];
fn button(r: Rect, index: usize) -> Rect {
    let width = ((r.w - 28 - 4 * 6) / 5).max(20);
    Rect {
        x: r.x + 14 + index as i32 * (width + 6),
        y: r.y + 48,
        w: width,
        h: 30,
    }
}
