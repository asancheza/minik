use super::{os, Buffer, Rect, Row};
use core::fmt::Write;
use minik_apps::recorder::{self as format, Error, Sink, Timeline, Writer, FRAME_BYTES};

struct File(Option<u64>);
impl File {
    fn preflight(&mut self) -> os::Result<()> {
        self.truncate(0)?;
        checked(unsafe { os::raw_syscall(os::FD_SYNC, self.0.ok_or(os::BAD_FD)?, 0, 0, 0) })
    }
}
impl Sink for File {
    fn write(&mut self, bytes: &[u8]) -> Result<usize, i64> {
        os::write_fd(self.0.ok_or(os::BAD_FD)?, bytes)
    }
    fn truncate(&mut self, length: u64) -> Result<(), i64> {
        checked(unsafe {
            os::raw_syscall(os::FD_TRUNCATE, self.0.ok_or(os::BAD_FD)?, length, 0, 0)
        })
    }
    fn finish(&mut self) -> Result<(), i64> {
        let Some(fd) = self.0.take() else {
            return Ok(());
        };
        let sync = checked(unsafe { os::raw_syscall(os::FD_SYNC, fd, 0, 0, 0) });
        let close = os::close(fd);
        if let Err(error) = close {
            os::eprintln!("recorder: close failed {error}");
        }
        sync.and(close)
    }
}
impl Drop for File {
    fn drop(&mut self) {
        if let Err(error) = self.finish() {
            os::eprintln!("recorder: file cleanup failed {error}");
        }
    }
}
struct Frame(u64);
impl Frame {
    fn new() -> os::Result<Self> {
        os::memory::reserve(
            FRAME_BYTES.div_ceil(os::PAGE_SIZE),
            os::VM_READ | os::VM_WRITE,
        )
        .map(Self)
    }
    fn pixels(&mut self) -> &mut [u8] {
        unsafe { core::slice::from_raw_parts_mut(self.0 as *mut u8, FRAME_BYTES) }
    }
}
impl Drop for Frame {
    fn drop(&mut self) {
        if let Err(error) = os::memory::unmap(self.0, FRAME_BYTES.div_ceil(os::PAGE_SIZE)) {
            os::eprintln!("recorder: frame cleanup failed {error}");
        }
    }
}
struct Session {
    capture: Option<os::audio::Capture>,
    writer: Writer<File>,
    frame: Frame,
    clock: Timeline,
    ready: bool,
    next_video: u64,
}
pub struct Recorder {
    pub visible: bool,
    mode: u8,
    live: Option<Session>,
    path: Buffer<128>,
    status: Buffer<256>,
    elapsed: u64,
    video_drops: u64,
    audio_drops: u64,
    overruns: u64,
    audio_base: u64,
    overrun_base: u64,
    bytes: u64,
    full_repaint: bool,
    ui_at: u64,
    nonce: u64,
    stop_unconfirmed: bool,
}
impl Recorder {
    pub fn new() -> Self {
        let mut status = Buffer::default();
        write!(status, "Ready. FSv4/v5 required. No capture until Start.").expect("bounded");
        Self {
            visible: false,
            mode: 1,
            live: None,
            path: Buffer::default(),
            status,
            elapsed: 0,
            video_drops: 0,
            audio_drops: 0,
            overruns: 0,
            bytes: 0,
            audio_base: 0,
            overrun_base: 0,
            full_repaint: false,
            ui_at: 0,
            nonce: 0,
            stop_unconfirmed: false,
        }
    }
    pub fn toggle(&mut self) {
        self.visible = self.live.is_some() || self.stop_unconfirmed || !self.visible;
    }
    pub fn bounds() -> Rect {
        Rect {
            x: 12,
            y: 48,
            w: 620,
            h: 216,
        }
    }
    pub fn contains(&self, x: i32, y: i32) -> bool {
        self.visible && Self::bounds().contains(x, y)
    }
    pub fn take_full_repaint(&mut self) -> bool {
        core::mem::take(&mut self.full_repaint)
    }
    pub fn needs_scene(&self) -> bool {
        self.live.is_some()
    }
    pub fn sample(&mut self, width: usize, height: usize, x: usize, y: usize, pixels: &[u32]) {
        if let Some(s) = &mut self.live {
            if !s.clock.paused() {
                format::sample_span(s.frame.pixels(), width, height, x, y, pixels);
            }
        }
    }
    pub fn presented(&mut self) {
        if let Some(s) = &mut self.live {
            s.ready = true;
        }
    }
    fn message(&mut self, text: &str) {
        self.status.clear();
        write!(self.status, "{text}").expect("bounded");
    }
    fn error(&mut self, error: Error) {
        os::eprintln!("recorder: {:?}; path={}", error, self.path.text());
        self.status.clear();
        if self.stop_unconfirmed {
            write!(
                self.status,
                "ERROR {error:?}; CAPTURE STOP UNCONFIRMED. DMA quarantined; reboot required."
            )
            .expect("bounded");
        } else if matches!(error, Error::StorageUnavailable(_)) {
            write!(
                self.status,
                "ERROR {error:?}: FSv4/v5 truncate/sync required. Capture never started."
            )
            .expect("bounded");
        } else {
            write!(
                self.status,
                "ERROR {error:?}; stopped. Inspect saved prefix; no silent recovery."
            )
            .expect("bounded");
        }
        self.visible = true;
    }
    fn start(&mut self) -> Result<(), Error> {
        if self.stop_unconfirmed {
            return Err(Error::Io(os::UNAVAILABLE));
        }
        let frame = Frame::new().map_err(Error::Io)?;
        let result = (|| {
            let now = os::monotonic_ms().map_err(Error::Io)?;
            let mut file = None;
            for _ in 0..8 {
                self.nonce = self.nonce.checked_add(1).ok_or(Error::Capacity)?;
                self.path.clear();
                write!(self.path, "/data/recording-{now}-{}.mkv", self.nonce).expect("bounded");
                match os::open_mode(
                    self.path.text(),
                    os::OPEN_CREATE | os::OPEN_WRITE | os::OPEN_EXCLUSIVE,
                    0o600,
                ) {
                    Ok(fd) => {
                        file = Some(File(Some(fd)));
                        break;
                    }
                    Err(os::EXISTS) => continue,
                    Err(error) => return Err(Error::Io(error)),
                }
            }
            let mut file = file.ok_or(Error::Io(os::EXISTS))?;
            file.preflight().map_err(Error::StorageUnavailable)?;
            let capacity = os::file_limit(self.path.text()).map_err(Error::Io)? as u64;
            let writer = Writer::new(file, capacity, self.mode)?;
            let capture = open_audio(self.mode, &mut self.stop_unconfirmed)?;
            let now = os::monotonic_ms().map_err(Error::Io)?;
            Ok(Session {
                writer,
                frame,
                capture,
                clock: Timeline::new(now),
                ready: false,
                next_video: now,
            })
        })();
        match result {
            Ok(session) => {
                self.live = Some(session);
                self.elapsed = 0;
                self.video_drops = 0;
                self.audio_drops = 0;
                self.overruns = 0;
                self.audio_base = 0;
                self.overrun_base = 0;
                self.bytes = 0;
                self.ui_at = 0;
                self.full_repaint = true;
                self.message("RECORDING - writing timestamped samples. Stop finalizes.");
                Ok(())
            }
            Err(error) => Err(error),
        }
    }
    fn drain(&mut self) -> Result<(), Error> {
        let Some(s) = &mut self.live else {
            return Ok(());
        };
        let Some(capture) = &s.capture else {
            return Ok(());
        };
        let mut packet = os::AudioPacket::EMPTY;
        for _ in 0..32 {
            capture.read(&mut packet).map_err(Error::Io)?;
            self.audio_drops = self.audio_base + packet.dropped_frames;
            self.overruns = self.overrun_base + packet.overruns;
            if packet.frames == 0 {
                break;
            }
            if packet.frames > 1024
                || !matches!(packet.source, os::CAPTURE_INTERNAL | os::CAPTURE_MICROPHONE)
            {
                return Err(Error::Invalid);
            }
            let Some((skip, timestamp)) =
                s.clock.audio(packet.timestamp_ms, packet.frames as usize)
            else {
                continue;
            };
            let length = (packet.frames as usize - skip) * 4;
            let bytes = unsafe {
                core::slice::from_raw_parts(
                    packet.samples.as_ptr().add(skip * 2).cast::<u8>(),
                    length,
                )
            };
            s.writer.block(
                if packet.source == os::CAPTURE_INTERNAL {
                    2
                } else {
                    3
                },
                timestamp,
                bytes,
            )?;
        }
        self.bytes = s.writer.bytes();
        Ok(())
    }
    fn pause_resume(&mut self) -> Result<(), Error> {
        self.drain()?;
        let Some(s) = &mut self.live else {
            return Ok(());
        };
        if s.clock.paused() {
            let capture = open_audio(self.mode, &mut self.stop_unconfirmed)?;
            let now = os::monotonic_ms().map_err(Error::Io)?;
            s.capture = capture;
            self.audio_base = self.audio_drops;
            self.overrun_base = self.overruns;
            s.clock.resume(now);
            s.ready = false;
            s.next_video = now;
            self.full_repaint = true;
            self.message("RECORDING - resumed; paused interval removed from both tracks.");
        } else {
            if let Some(capture) = s.capture.take() {
                if let Err(error) = capture.close() {
                    self.stop_unconfirmed = true;
                    return Err(Error::Io(error));
                }
            }
            s.clock.pause(os::monotonic_ms().map_err(Error::Io)?);
            self.message("PAUSED - audio lease released; no images/audio captured.");
        }
        Ok(())
    }
    fn stop(&mut self, cancel: bool) -> Result<(), Error> {
        let mut result = if cancel { Ok(()) } else { self.drain() };
        if let Some(mut s) = self.live.take() {
            self.bytes = s.writer.bytes();
            if let Some(capture) = s.capture.take() {
                if let Err(error) = capture.close() {
                    self.stop_unconfirmed = true;
                    result = Err(Error::Io(error));
                }
            }
            if cancel {
                match s.writer.discard() {
                    Ok(()) => self.bytes = 0,
                    Err(error) => result = Err(error),
                }
            } else if let Err(error) = s.writer.finish() {
                result = Err(error);
            }
        }
        if cancel {
            result?;
            self.message("Cancelled - own file emptied; empty entry retained. Capture released.");
        } else {
            result?;
            self.message("Saved - capture released; timestamp gaps preserve losses.");
        }
        Ok(())
    }
    pub fn click(&mut self, x: i32, y: i32) {
        if self.live.is_none() && !self.stop_unconfirmed {
            if let Some(index) = (0..4).find(|index| source_button(*index).contains(x, y)) {
                self.mode = [1, 2, 3, 0][index];
                return;
            }
        }
        let Some(index) = (0..5).find(|index| button(*index).contains(x, y)) else {
            return;
        };
        let result = match index {
            0 if self.live.is_none() => self.start(),
            1 if self.live.is_some() => self.pause_resume(),
            2 if self.live.is_some() => self.stop(false),
            3 if self.live.is_some() => self.stop(true),
            4 => {
                let result = if self.stop_unconfirmed {
                    Err(Error::Io(os::UNAVAILABLE))
                } else if self.live.is_some() {
                    self.stop(false)
                } else {
                    Ok(())
                };
                if result.is_ok() {
                    self.visible = false;
                }
                result
            }
            _ => Ok(()),
        };
        if let Err(error) = result {
            if let Err(cleanup) = self.stop(false) {
                os::eprintln!("recorder: stop after error {cleanup:?}");
            }
            self.error(error);
        }
    }
    pub fn tick(&mut self) -> bool {
        match self.tick_inner() {
            Ok(changed) => changed,
            Err(error) => {
                if let Err(cleanup) = self.stop(false) {
                    os::eprintln!("recorder: cleanup {cleanup:?}");
                }
                self.error(error);
                true
            }
        }
    }
    fn tick_inner(&mut self) -> Result<bool, Error> {
        if self.live.is_none() {
            return Ok(false);
        }
        self.drain()?;
        let now = os::monotonic_ms().map_err(Error::Io)?;
        let s = self.live.as_mut().expect("checked");
        self.elapsed = s.clock.elapsed(now);
        if !s.clock.paused() && s.ready && now >= s.next_video {
            self.video_drops += (now - s.next_video) / format::INTERVAL_MS;
            s.next_video = now + format::INTERVAL_MS;
            s.writer.block(1, self.elapsed, s.frame.pixels())?;
            self.bytes = s.writer.bytes();
        }
        let changed = now >= self.ui_at;
        if changed {
            self.ui_at = now + 250;
        }
        Ok(changed)
    }
    pub fn draw(&self, row: &mut Row<'_>) {
        if !self.visible {
            return;
        }
        let r = Self::bounds();
        row.rect(r, 0x18202d);
        let active = self.live.as_ref().is_some_and(|s| !s.clock.paused());
        row.circle(
            r.x + 14,
            r.y + 16,
            5,
            if active || self.stop_unconfirmed {
                0xff344f
            } else {
                0xdcae50
            },
        );
        row.text(
            r.x + 28,
            r.y + 6,
            if self.stop_unconfirmed {
                "CAPTURE ERROR - STOP UNCONFIRMED"
            } else if active {
                "REC - SCREEN RECORDER"
            } else {
                "Screen Recorder"
            },
            0xffffff,
        );
        for (index, label) in [
            "Internal PCM",
            "Microphone",
            "Both (2 tracks)",
            "Silent video",
        ]
        .iter()
        .enumerate()
        {
            let selected = self.mode == [1, 2, 3, 0][index];
            row.rect(
                source_button(index),
                if selected { 0x475f95 } else { 0x283244 },
            );
            row.text(r.x + 18 + index as i32 * 140, r.y + 42, label, 0xffffff);
        }
        let paused = self.live.as_ref().is_some_and(|s| s.clock.paused());
        for (index, label) in [
            "Start",
            if paused { "Resume" } else { "Pause" },
            "Stop / Save",
            "Cancel",
            "Close",
        ]
        .iter()
        .enumerate()
        {
            row.rect(button(index), 0x34445d);
            row.text(r.x + 18 + index as i32 * 112, r.y + 82, label, 0xffffff);
        }
        let mut line = Buffer::<256>::default();
        write!(
            line,
            "{}.{:03}s  {} bytes  missed video:{}  lost PCM:{}  ADC stalls:{}",
            self.elapsed / 1000,
            self.elapsed % 1000,
            self.bytes,
            self.video_drops,
            self.audio_drops,
            self.overruns
        )
        .expect("bounded");
        row.text(r.x + 12, r.y + 116, line.text(), 0xffdca0);
        row.text(r.x + 12, r.y + 140, self.path.text(), 0xa9d1ff);
        row.text(r.x + 12, r.y + 164, self.status.text(), 0xffffff);
        row.text(
            r.x + 12,
            r.y + 188,
            "160x100 BGR / variable timestamps / MKV / no camera or streaming",
            0xb5c0d0,
        );
    }
}
fn checked(code: i64) -> os::Result<()> {
    if code < 0 {
        Err(code)
    } else {
        Ok(())
    }
}
fn open_audio(mode: u8, stop_unconfirmed: &mut bool) -> Result<Option<os::audio::Capture>, Error> {
    if mode == 0 {
        return Ok(None);
    }
    match os::audio::Capture::open(mode as u64) {
        Ok(capture) => Ok(Some(capture)),
        Err(error) => {
            if mode as u64 & os::CAPTURE_MICROPHONE != 0 && error == os::TIMED_OUT {
                *stop_unconfirmed = true;
            }
            Err(Error::Io(error))
        }
    }
}
fn source_button(index: usize) -> Rect {
    let r = Recorder::bounds();
    Rect {
        x: r.x + 12 + index as i32 * 140,
        y: r.y + 38,
        w: 134,
        h: 28,
    }
}
fn button(index: usize) -> Rect {
    let r = Recorder::bounds();
    Rect {
        x: r.x + 12 + index as i32 * 112,
        y: r.y + 78,
        w: 106,
        h: 28,
    }
}
