use super::{os, Rect, Row};
use core::fmt::Write;
use minik_apps::{
    desktop::Text,
    media::{self, Player, State},
};

pub struct Video {
    player: Option<Player>,
    source: Text<1100>,
    status: Text<192>,
    credit: Text<96>,
    repeat: bool,
}
impl Video {
    pub fn new(source: &str, credit: &str, repeat: bool) -> os::Result<Self> {
        let mut video = Self {
            player: None,
            source: Text::default(),
            status: Text::default(),
            credit: Text::default(),
            repeat,
        };
        video.source.set(source).map_err(|_| os::INVALID)?;
        video.credit.set(credit).map_err(|_| os::INVALID)?;
        video
            .status
            .set("Loading bounded native MPEG-1 video; audio is unsupported.")
            .expect("bounded");
        Ok(video)
    }
    pub fn load(&mut self) {
        let source = if self.source.as_str().starts_with("https://") {
            media::native::Source::Https(self.source.as_str())
        } else {
            media::native::Source::TrustedFile(self.source.as_str())
        };
        let result: Result<(), media::native::LoadError> = (|| {
            let mut player = media::native::open(source)?;
            let now = os::monotonic_ms().map_err(media::native::LoadError::System)?;
            player.play(now).map_err(media::native::LoadError::Media)?;
            player.tick(now).map_err(media::native::LoadError::Media)?;
            let (w, h) = player.dimensions();
            self.player = Some(player);
            self.status.set("Native video loaded. Space play/pause | R restart | Left/Right seek5s | audio unsupported").expect("bounded");
            os::println!(
                "video: loaded {}x{} RGB24; native window; audio unsupported",
                w,
                h
            );
            Ok(())
        })();
        if let Err(error) = result {
            self.status.set("").expect("empty");
            let _ = write!(self.status, "Video load failed: {}", error);
            os::eprintln!("video: load failed ({:?})", error);
        }
    }
    fn report(&mut self, result: Result<(), media::Error>) {
        if let Err(error) = result {
            self.status.set("").expect("empty");
            let _ = write!(self.status, "Video operation failed: {:?}", error);
            os::eprintln!("video: operation failed ({:?})", error);
        }
    }
    pub fn key(&mut self, code: u64, bytes: &[u8], now: u64) -> bool {
        if code & 128 != 0 && code < 256 {
            return false;
        }
        let Some(player) = &mut self.player else {
            return false;
        };
        let result = match (code, bytes) {
            (_, b" " | b"p") => {
                if player.state() == State::Playing {
                    player.pause(now)
                } else {
                    player.play(now)
                }
            }
            (_, b"r") => player.seek_ms(0, now).and_then(|()| player.play(now)),
            (0x14b, _) => player.seek_ms(player.current_time_ms().saturating_sub(5000), now),
            (0x14d, _) => {
                let duration = player.duration_ms();
                let position = player.current_time_ms().saturating_add(5000);
                player.seek_ms(
                    if duration != 0 {
                        position.min(duration.saturating_sub(40))
                    } else {
                        position
                    },
                    now,
                )
            }
            _ => return false,
        };
        self.report(result);
        true
    }
    pub fn tick(&mut self, now: u64, active: bool) -> bool {
        let Some(player) = &mut self.player else {
            return false;
        };
        if !active && player.state() == State::Playing {
            let result = player.pause(now);
            self.report(result);
            return true;
        }
        if self.repeat && active && player.state() == State::Ended {
            let stats = player.stats();
            os::println!(
                "video: cycle duration={} decoded={} presented={} dropped={} max_late={}",
                player.duration_ms(),
                stats.decoded,
                stats.presented,
                stats.dropped,
                stats.max_lateness_ms
            );
            if let Err(error) = player.play(now) {
                self.report(Err(error));
                return true;
            }
            os::println!("video: loop restarted natively");
        }
        let previous = player.state();
        match player.tick(now) {
            Ok(changed) => changed || previous != player.state(),
            Err(error) => {
                self.report(Err(error));
                true
            }
        }
    }
    fn viewport(r: Rect) -> Rect {
        Rect {
            x: r.x + 12,
            y: r.y + 48,
            w: r.w - 24,
            h: r.h - 134,
        }
    }
    pub fn picture(&self, r: Rect) -> Rect {
        let viewport = Self::viewport(r);
        let Some(player) = &self.player else {
            return viewport;
        };
        let (width, height) = player.dimensions();
        let (width, height) = (width as i32, height as i32);
        let (w, h) = if viewport.w * height <= viewport.h * width {
            (viewport.w, viewport.w * height / width)
        } else {
            (viewport.h * width / height, viewport.h)
        };
        Rect {
            x: viewport.x + (viewport.w - w) / 2,
            y: viewport.y + (viewport.h - h) / 2,
            w,
            h,
        }
    }
    pub fn click(&mut self, x: i32, y: i32, r: Rect, now: u64) {
        let viewport = Self::viewport(r);
        let controls = viewport.y + viewport.h + 10;
        if y >= controls && y < controls + 30 {
            if x < r.x + 106 {
                self.key(0, b" ", now);
            } else if x < r.x + 202 {
                self.key(0, b"r", now);
            } else if x >= r.x + 216 && x < r.x + r.w - 16 {
                let Some(player) = &mut self.player else {
                    return;
                };
                let duration = player.duration_ms();
                if duration == 0 {
                    self.status
                        .set("Duration is unknown until native EOF; use Left/Right bounded seek.")
                        .expect("bounded");
                    return;
                }
                let width = (r.w - 232).max(1) as u64;
                let position = (x - r.x - 216).max(0) as u64 * duration / width;
                let result = player.seek_ms(position.min(duration.saturating_sub(40)), now);
                self.report(result);
            }
        }
    }
    pub fn trace(&self, r: Rect) {
        if let Some(player) = &self.player {
            let s = player.stats();
            os::println!("video: state={:?} time={} duration={} decoded={} presented={} dropped={} late={} max_late={}",
                player.state(),player.current_time_ms(),player.duration_ms(),s.decoded,s.presented,s.dropped,s.late_frames,s.max_lateness_ms);
            if let Some(frame) = player.frame() {
                let image = self.picture(r);
                for part in 1..=3 {
                    let dx = image.w * part / 4;
                    let dy = image.h / 2;
                    let sx = dx as usize * frame.width as usize / image.w as usize;
                    let sy = dy as usize * frame.height as usize / image.h as usize;
                    let at = sy * frame.stride + sx * 3;
                    os::println!(
                        "video: sample time={} at={},{} rgb={},{},{}",
                        player.current_time_ms(),
                        image.x + dx,
                        image.y + dy,
                        frame.rgb[at],
                        frame.rgb[at + 1],
                        frame.rgb[at + 2]
                    );
                }
            }
        }
    }
    pub fn playing(&self) -> bool {
        self.player
            .as_ref()
            .is_some_and(|player| player.state() == State::Playing)
    }
    pub fn ended(&self) -> bool {
        self.player
            .as_ref()
            .is_some_and(|player| player.state() == State::Ended)
    }
    pub fn controls(r: Rect) -> Rect {
        let viewport = Self::viewport(r);
        Rect {
            x: r.x + 12,
            y: viewport.y + viewport.h + 10,
            w: r.w - 24,
            h: 48,
        }
    }
    pub fn draw_frame(&self, row: &mut Row<'_>, r: Rect) {
        let viewport = Self::viewport(r);
        row.rect(viewport, 0x080b12);
        if let Some(frame) = self.player.as_ref().and_then(|player| player.frame()) {
            let image = self.picture(r);
            let scale = row.scale;
            if row.physical_y >= image.y * scale && row.physical_y < (image.y + image.h) * scale {
                let sy = (row.physical_y - image.y * scale) as usize * frame.height as usize
                    / (image.h * scale) as usize;
                let left = (image.x * scale).max(row.x);
                let right = ((image.x + image.w) * scale).min(row.x + row.pixels.len() as i32);
                let span = (image.w * scale) as usize;
                let offset = (left - image.x * scale) as usize * frame.width as usize;
                let mut sx = offset / span;
                let mut remainder = offset % span;
                for x in left..right {
                    let at = sy * frame.stride + sx * 3;
                    let color = u32::from(frame.rgb[at]) << 16
                        | u32::from(frame.rgb[at + 1]) << 8
                        | u32::from(frame.rgb[at + 2]);
                    row.pixels[(x - row.x) as usize] = color;
                    remainder += frame.width as usize;
                    while remainder >= span {
                        remainder -= span;
                        sx += 1;
                    }
                }
            }
        } else {
            row.text(
                viewport.x + 20,
                viewport.y + 24,
                "No decoded video frame",
                0xdce1ec,
            );
        }
    }
    pub fn draw(&self, row: &mut Row<'_>, r: Rect) {
        self.draw_frame(row, r);
        let viewport = Self::viewport(r);
        let y = viewport.y + viewport.h + 10;
        let playing = self
            .player
            .as_ref()
            .is_some_and(|p| p.state() == State::Playing);
        row.rounded(
            Rect {
                x: r.x + 12,
                y,
                w: 88,
                h: 30,
            },
            7,
            0x394150,
            255,
        );
        row.text(
            r.x + 26,
            y + 4,
            if playing { "Pause" } else { "Play" },
            0xdce1ec,
        );
        row.rounded(
            Rect {
                x: r.x + 110,
                y,
                w: 88,
                h: 30,
            },
            7,
            0x394150,
            255,
        );
        row.text(r.x + 118, y + 4, "Restart", 0xdce1ec);
        row.rounded(
            Rect {
                x: r.x + 216,
                y: y + 11,
                w: r.w - 232,
                h: 8,
            },
            4,
            0x394150,
            255,
        );
        let mut time = Text::<96>::default();
        if let Some(player) = &self.player {
            let duration = player.duration_ms();
            if duration != 0 {
                let width = (r.w - 232) as u64 * player.current_time_ms().min(duration) / duration;
                row.rounded(
                    Rect {
                        x: r.x + 216,
                        y: y + 11,
                        w: width as i32,
                        h: 8,
                    },
                    4,
                    0x57d8c3,
                    255,
                );
                let _ = write!(
                    time,
                    "{} / {} ms | {:?}",
                    player.current_time_ms(),
                    duration,
                    player.state()
                );
            } else {
                let _ = write!(
                    time,
                    "{} ms / duration unknown | {:?}",
                    player.current_time_ms(),
                    player.state()
                );
            }
        }
        row.sized_text(r.x + 216, y + 23, time.as_str(), 0xb5bdcf, 12);
        let width = ((r.w - 32) / 8).max(1) as usize;
        for (i, line) in self
            .status
            .as_str()
            .as_bytes()
            .chunks(width)
            .take(if self.credit.as_str().is_empty() {
                2
            } else {
                1
            })
            .enumerate()
        {
            row.sized_text(
                r.x + 16,
                r.y + r.h - 40 + i as i32 * 16,
                core::str::from_utf8(line).expect("ASCII"),
                0xb5bdcf,
                12,
            );
        }
        if !self.credit.as_str().is_empty() {
            row.sized_text(r.x + 16, r.y + r.h - 24, "Source:", 0xb5bdcf, 12);
            row.sized_text(r.x + 72, r.y + r.h - 24, self.credit.as_str(), 0xdce1ec, 12);
        }
    }
}
