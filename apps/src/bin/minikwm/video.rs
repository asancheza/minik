use super::{os, Rect, Row};
use core::fmt::Write;
use minik_apps::{
    desktop::Text,
    media::{
        self,
        session::{Failure, Session},
        source::{MediaSource, URL_LIMIT},
        State,
    },
};

pub struct Video {
    session: Session,
    source: Text<1100>,
    address: Text<URL_LIMIT>,
    status: Text<192>,
    credit: Text<96>,
    repeat: bool,
    editing: bool,
    replace: bool,
    url_source: bool,
    auto_start: bool,
    stage: &'static str,
}
impl Video {
    pub fn new(source: &str, credit: &str, repeat: bool) -> os::Result<Self> {
        let mut video = Self {
            session: Session::new(),
            source: Text::default(),
            address: Text::default(),
            status: Text::default(),
            credit: Text::default(),
            repeat,
            editing: false,
            replace: false,
            url_source: !source.starts_with('/'),
            auto_start: false,
            stage: "",
        };
        video.source.set(source).map_err(|_| os::INVALID)?;
        video.credit.set(credit).map_err(|_| os::INVALID)?;
        video
            .status
            .set("Bounded native video. Open URL / Ctrl-L for HTTPS.")
            .expect("bounded");
        Ok(video)
    }
    pub fn load(&mut self) {
        self.session.cancel();
        self.auto_start = false;
        self.stage = "";
        let source = if self.url_source {
            MediaSource::from_url(self.source.as_str())
        } else {
            MediaSource::trusted_file(self.source.as_str())
        };
        match source
            .map_err(Failure::Source)
            .and_then(|source| self.session.open(source))
        {
            Ok(()) => {
                self.status
                    .set("Loading bounded complete file; Esc cancel; not live streaming")
                    .expect("bounded");
                os::println!("video: owned async source load started; complete-file limit=1MiB budget=30000ms");
            }
            Err(error) => self.failure(error),
        }
    }
    fn failure(&mut self, error: Failure) {
        self.status.set("").expect("empty");
        let _ = write!(self.status, "Video: {error}");
        os::eprintln!("video: load failed ({error})");
        if let Err(error) = super::report_memory("video-load-error") {
            os::eprintln!("video: memory observation failed {error}");
        }
    }
    fn report(&mut self, result: Result<(), media::Error>) {
        if let Err(error) = result {
            self.status.set("").expect("empty");
            let _ = write!(self.status, "Video operation failed: {error}");
            os::eprintln!("video: operation failed ({error})");
        }
    }
    fn focus_url(&mut self, now: u64) {
        if let Some(player) = self.session.player_mut() {
            if player.state() == State::Playing {
                if let Err(error) = player.pause(now) {
                    self.report(Err(error));
                    return;
                }
            }
        }
        if self.session.loading() {
            self.session.cancel();
        }
        self.address
            .set(if self.url_source {
                self.source.as_str()
            } else {
                ""
            })
            .expect("same bound");
        self.editing = true;
        self.replace = true;
        self.auto_start = false;
        self.status
            .set("HTTPS video URL | Enter open | Esc cancel | YouTube not yet available")
            .expect("bounded");
    }
    pub fn address_only(&self, bytes: &[u8]) -> bool {
        self.editing
            && (matches!(bytes, b"\x08" | b"\x7f")
                || !bytes.is_empty()
                    && bytes.iter().all(|b| (32..127).contains(b))
                    && (if self.replace {
                        0
                    } else {
                        self.address.as_str().len()
                    }) + bytes.len()
                        <= URL_LIMIT)
    }
    pub fn address_damage(r: Rect) -> Rect {
        Rect {
            x: r.x + 12,
            y: r.y + 44,
            w: (r.w - 24).max(1),
            h: 30,
        }
    }
    pub fn key(&mut self, code: u64, bytes: &[u8], now: u64) -> bool {
        if code & 128 != 0 && code < 256 {
            return false;
        }
        if bytes == [12] || !self.editing && bytes == b"o" {
            self.focus_url(now);
            return true;
        }
        if self.editing && code == 0 && matches!(bytes, b"p" | b"r") {
            self.editing = false;
        }
        if self.editing {
            match bytes {
                b"\r" | b"\n" => {
                    self.source.set(self.address.as_str()).expect("same bound");
                    self.credit.set("").expect("empty");
                    self.url_source = true;
                    self.repeat = false;
                    self.editing = false;
                    self.load();
                }
                b"\x08" | b"\x7f" => {
                    if self.replace {
                        self.address.set("").expect("empty");
                    } else {
                        self.address.pop();
                    }
                    self.replace = false;
                }
                _ if code == 1 => {
                    self.editing = false;
                    self.status
                        .set(if self.session.player().is_some() {
                            "URL edit cancelled; Space resumes existing video"
                        } else {
                            "URL edit cancelled; no video loaded"
                        })
                        .expect("bounded");
                }
                _ => {
                    if bytes.is_empty() || !bytes.iter().all(|b| (32..127).contains(b)) {
                        return true;
                    }
                    if self.replace {
                        self.address.set("").expect("empty");
                        self.replace = false;
                    }
                    if self.address.as_str().len() + bytes.len() > URL_LIMIT {
                        self.status
                            .set("URL exceeds the 1100-byte limit")
                            .expect("bounded");
                    } else {
                        for &byte in bytes {
                            assert!(self.address.push(byte));
                        }
                    }
                }
            }
            return true;
        }
        if code == 1 && self.session.loading() {
            self.session.cancel();
            self.status
                .set("Media load cancelled; previous video retired")
                .expect("bounded");
            os::println!("video: URL load cancelled");
            return true;
        }
        if bytes == b"r" && self.session.player().is_some_and(|p| !p.can_seek()) {
            self.load();
            return true;
        }
        let Some(player) = self.session.player_mut() else {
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
        match self.session.poll() {
            Ok(true) => {
                let player = self.session.player().expect("ready");
                let (w, h) = player.dimensions();
                self.status.set("").expect("empty");
                let _ = write!(
                    self.status,
                    "{}; {}. Space play/pause | R {} | Ctrl-L URL",
                    player.codec(),
                    player.audio_label(),
                    if player.can_seek() {
                        "restart"
                    } else {
                        "reload"
                    }
                );
                os::println!(
                    "video: loaded {}x{} RGB24; native window; codec={} audio={}",
                    w,
                    h,
                    player.codec(),
                    player.audio_label()
                );
                if let Err(error) = super::report_memory("video-loaded") {
                    os::eprintln!("video: memory observation failed {error}");
                }
                self.auto_start = true;
                return true;
            }
            Err(error) => {
                self.failure(error);
                return true;
            }
            Ok(false) => {}
        }
        if self.session.loading() {
            let stage = self.session.stage();
            if self.stage != stage {
                self.stage = stage;
                self.status.set("").expect("empty");
                let _ = write!(
                    self.status,
                    "Loading {stage}; Esc cancel; bounded complete file, not live"
                );
                return true;
            }
        }
        if self.auto_start && active && !self.editing {
            self.auto_start = false;
            let result = self.session.player_mut().expect("loaded").play(now);
            if result.is_ok() {
                os::println!("video: playback started");
            }
            self.report(result);
            return true;
        }
        let Some(player) = self.session.player_mut() else {
            return false;
        };
        if !active && player.state() == State::Playing {
            let result = player.pause(now);
            self.report(result);
            return true;
        }
        if self.repeat && active && !self.editing && player.state() == State::Ended {
            if let Some(stats) = player.stats() {
                os::println!(
                    "video: cycle duration={} decoded={} presented={} dropped={} max_late={}",
                    player.duration_ms(),
                    stats.decoded,
                    stats.presented,
                    stats.dropped,
                    stats.max_lateness_ms
                );
            }
            if !player.can_seek() {
                self.load();
                return true;
            }
            if let Err(error) = player.play(now) {
                self.report(Err(error));
                return true;
            }
            os::println!("video: loop restarted natively");
        }
        let previous = player.state();
        match player.tick(now) {
            Ok(changed) => {
                if previous != State::Ended && player.state() == State::Ended {
                    #[cfg(feature = "modern-media")]
                    if let Some(stats) = player.selection_stats() {
                        os::println!(
                            "video: modern EOF selected={} dropped={} ring-blocks={} max-decode-ms={}",
                            stats.selected, stats.dropped, stats.ring_blocks, stats.maximum_decode_ms
                        );
                    }
                    if player.audio_supported() {
                        match player.audio_status() {
                            Ok(audio) => os::println!(
                                "video: native EOF played={} queued={} underruns={}",
                                audio.played_frames,
                                audio.queued_frames,
                                audio.underruns
                            ),
                            Err(error) => {
                                os::eprintln!("video: EOF audio status failed {error:?}");
                            }
                        }
                    } else {
                        os::println!("video: native EOF; {}", player.audio_label());
                    }
                    if let Err(error) = super::report_memory("video-ended") {
                        os::eprintln!("video: memory observation failed {error}");
                    }
                }
                changed || previous != player.state()
            }
            Err(error) => {
                self.report(Err(error));
                true
            }
        }
    }
    fn viewport(r: Rect) -> Rect {
        Rect {
            x: r.x + 12,
            y: r.y + 88,
            w: (r.w - 24).max(1),
            h: (r.h - 174).max(1),
        }
    }
    pub fn picture(&self, r: Rect) -> Rect {
        let viewport = Self::viewport(r);
        let Some(player) = self.session.player() else {
            return viewport;
        };
        let (width, height) = player.dimensions();
        let (width, height) = (width as i32, height as i32);
        let (w, h) = if viewport.w * height <= viewport.h * width {
            (viewport.w, viewport.w * height / width)
        } else {
            (viewport.h * width / height, viewport.h)
        };
        let (w, h) = (w.max(1), h.max(1));
        Rect {
            x: viewport.x + (viewport.w - w) / 2,
            y: viewport.y + (viewport.h - h) / 2,
            w,
            h,
        }
    }
    pub fn click(&mut self, x: i32, y: i32, r: Rect, now: u64) {
        if y >= r.y + 44 && y < r.y + 74 && x >= r.x + 12 && x < r.x + r.w - 12 {
            if self.editing && x >= r.x + r.w - 108 {
                self.key(28, b"\r", now);
            } else if !self.editing {
                self.focus_url(now);
            }
            return;
        }
        let viewport = Self::viewport(r);
        let controls = viewport.y + viewport.h + 10;
        if y >= controls && y < controls + 30 {
            self.editing = false;
            if x < r.x + 106 {
                self.key(0, b" ", now);
            } else if x < r.x + 202 {
                self.key(0, b"r", now);
            } else if x >= r.x + 216 && x < r.x + r.w - 16 {
                let Some(player) = self.session.player_mut() else {
                    return;
                };
                if !player.can_seek() {
                    self.status
                        .set("Seek unavailable for this WebM profile; R reloads source")
                        .expect("bounded");
                    return;
                }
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
        if let Some(player) = self.session.player() {
            if let Some(s) = player.stats() {
                os::println!("video: state={:?} time={} duration={} decoded={} presented={} dropped={} late={} max_late={}",
                    player.state(),player.current_time_ms(),player.duration_ms(),s.decoded,s.presented,s.dropped,s.late_frames,s.max_lateness_ms);
            } else {
                os::println!(
                    "video: state={:?} time={} duration={} codec={}",
                    player.state(),
                    player.current_time_ms(),
                    player.duration_ms(),
                    player.codec()
                );
            }
            if let Ok(audio) = player.audio_status() {
                os::println!(
                    "video: PCM played={} queued={} underruns={}",
                    audio.played_frames,
                    audio.queued_frames,
                    audio.underruns
                );
            }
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
        self.session
            .player()
            .is_some_and(|player| player.state() == State::Playing)
    }
    pub fn ended(&self) -> bool {
        self.session
            .player()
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
        if let Some(frame) = self.session.player().and_then(|player| player.frame()) {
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
                    row.pixels[(x - row.x) as usize] = color | 0xff000000;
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
        let field = Rect {
            x: r.x + 12,
            y: r.y + 44,
            w: (r.w - 132).max(1),
            h: 30,
        };
        row.rounded(
            field,
            6,
            if self.editing { 0x2d3e60 } else { 0x151d27 },
            255,
        );
        let value = if self.editing {
            self.address.as_str()
        } else {
            self.source.as_str()
        };
        let count = ((field.w - 16).max(0) / 8) as usize;
        let shown = if self.editing {
            &value[value.len().saturating_sub(count)..]
        } else {
            &value[..value.len().min(count)]
        };
        row.sized_text(
            field.x + 8,
            field.y + 5,
            if value.is_empty() {
                "https://..."
            } else {
                shown
            },
            0xdce1ec,
            12,
        );
        row.rounded(
            Rect {
                x: r.x + r.w - 108,
                y: r.y + 44,
                w: 96,
                h: 30,
            },
            6,
            0x394150,
            255,
        );
        row.sized_text(
            r.x + r.w - 100,
            r.y + 49,
            if self.editing { "Go" } else { "Open URL" },
            0xdce1ec,
            12,
        );
        self.draw_frame(row, r);
        let viewport = Self::viewport(r);
        let y = viewport.y + viewport.h + 10;
        let playing = self
            .session
            .player()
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
        row.text(
            r.x + 118,
            y + 4,
            if self.session.player().is_some_and(|p| !p.can_seek()) {
                "Reload"
            } else {
                "Restart"
            },
            0xdce1ec,
        );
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
        if let Some(player) = self.session.player() {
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
