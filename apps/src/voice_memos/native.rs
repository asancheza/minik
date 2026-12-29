//! Native adapter: bounded disk streaming and the shared token-owned capture API.
#[cfg(not(target_os = "none"))]
use super::host::os;
use super::*;
#[cfg(target_os = "none")]
use minik_user as os;

struct File(u64);
impl File {
    fn open(path: &str, flags: u64) -> os::Result<Self> {
        os::open(path, flags).map(Self)
    }
    fn read_exact(&self, bytes: &mut [u8]) -> os::Result<()> {
        let mut used = 0;
        while used < bytes.len() {
            let n = os::read(self.0, &mut bytes[used..])?;
            if n == 0 {
                return Err(os::DISK_IO);
            }
            used += n;
        }
        Ok(())
    }
    fn seek(&self, at: u64) -> os::Result<()> {
        if os::seek(self.0, at as i64, 0)? as u64 != at {
            return Err(os::DISK_IO);
        }
        Ok(())
    }
}
impl Drop for File {
    fn drop(&mut self) {
        if let Err(e) = os::close(self.0) {
            os::eprintln!("voice-memos: close failed {}", e);
        }
    }
}
struct Draft {
    file: File,
    path: Text<127>,
    bytes: u64,
}
pub struct Client {
    pub model: Model,
    capture: Option<os::audio::Capture>,
    draft: Option<Draft>,
    output: Option<os::audio::Output>,
    playback: Option<File>,
    scanner: Option<File>,
    scan_left: u64,
    packet: os::AudioPacket,
    pcm: [i16; 2048],
    bytes: [u8; 4096],
    queued: usize,
    sent: usize,
    read_frames: u64,
    draining: bool,
    last_data: u64,
    last_ui: u64,
    replace_entry: bool,
    committed: bool,
    dirty: bool,
}
impl Client {
    /// # Safety
    /// `p` must point to a fresh aligned writable allocation of `Self`.
    pub unsafe fn init_at(p: *mut Self) {
        use core::ptr::addr_of_mut;
        addr_of_mut!((*p).model).write(Model::default());
        addr_of_mut!((*p).capture).write(None);
        addr_of_mut!((*p).draft).write(None);
        addr_of_mut!((*p).output).write(None);
        addr_of_mut!((*p).playback).write(None);
        addr_of_mut!((*p).scanner).write(None);
        addr_of_mut!((*p).scan_left).write(0);
        addr_of_mut!((*p).packet).write(os::AudioPacket::EMPTY);
        addr_of_mut!((*p).pcm).write([0; 2048]);
        addr_of_mut!((*p).bytes).write([0; 4096]);
        addr_of_mut!((*p).queued).write(0);
        addr_of_mut!((*p).sent).write(0);
        addr_of_mut!((*p).read_frames).write(0);
        addr_of_mut!((*p).draining).write(false);
        addr_of_mut!((*p).last_data).write(0);
        addr_of_mut!((*p).last_ui).write(0);
        addr_of_mut!((*p).replace_entry).write(false);
        addr_of_mut!((*p).committed).write(false);
        addr_of_mut!((*p).dirty).write(true);
        let client = &mut *p;
        if let Err(e) = client.load() {
            client.fail(e);
        }
    }
    fn message(&mut self, text: &str) {
        self.model
            .status
            .set(text)
            .expect("bounded Voice Memos status");
        self.dirty = true;
    }
    fn fail(&mut self, e: i64) {
        if let Err(cleanup) = self.release_capture() {
            os::eprintln!("voice-memos: capture cleanup failed {}", cleanup);
        }
        self.stop_playback();
        self.scanner = None;
        self.model.level = 0;
        self.model.mode = if self.draft.is_some() {
            Mode::Paused
        } else {
            Mode::Idle
        };
        self.model.status.set("").unwrap();
        if e == os::FS_VERSION {
            self.model.status.set("Filesystem v4/v5 required for safe WAV save, rename and delete. Microphone off.").unwrap();
        } else if self.committed {
            write!(self.model.status, "File change visible, but {} ({}). Durability unconfirmed; inspect folder before repeating.",
                os::error_message(e), e).expect("bounded");
        } else if e == os::UNAVAILABLE
            && self.draft.is_some()
            && (self.packet.dropped_frames != 0 || self.packet.overruns != 0)
        {
            write!(
                self.model.status,
                "Input lost {} frames / {} overruns. Mic off. Save partial or discard.",
                self.packet.dropped_frames, self.packet.overruns
            )
            .expect("bounded");
        } else {
            write!(
                self.model.status,
                "{} ({}). Mic off. {}",
                os::error_message(e),
                e,
                if self.draft.is_some() {
                    "Draft retained: Save retries; Cancel discards."
                } else {
                    "Check device/storage; retry explicitly."
                }
            )
            .expect("bounded error");
        }
        os::eprintln!("voice-memos: {}", self.model.status.as_str());
        self.dirty = true;
    }
    fn load(&mut self) -> os::Result<()> {
        match os::create(ROOT, true) {
            Ok(()) => os::control::chmod(ROOT, 0o700)?,
            Err(os::EXISTS) => (),
            Err(e) => return Err(e),
        }
        Self::check_storage()?;
        self.model.limit = frame_limit(Self::storage_capacity()?);
        self.model.count = 0;
        self.model.selected = None;
        self.model.offset = 0;
        let mut rejected = false;
        let mut full = false;
        for index in 0..1024 {
            let Some(entry) = os::read_dir(ROOT, index)? else {
                break;
            };
            if index == 1023 {
                full = true;
            }
            let end = entry
                .name
                .iter()
                .position(|&b| b == 0)
                .unwrap_or(entry.name.len());
            let Ok(name) = core::str::from_utf8(&entry.name[..end]) else {
                rejected = true;
                continue;
            };
            if name.ends_with(".pending") {
                rejected = true;
                continue;
            }
            let Some(title) = name.strip_suffix(".wav") else {
                continue;
            };
            if !title_valid(title) || entry.kind != 0 {
                rejected = true;
                continue;
            }
            let file = File::open(
                path(title).map_err(|_| os::INVALID)?.as_str(),
                os::OPEN_READ,
            )?;
            let mut h = [0; HEADER];
            let size = os::control::fstat(file.0)?.size;
            if size < HEADER as u64 {
                rejected = true;
                continue;
            }
            file.read_exact(&mut h)?;
            let Some(frames) = wav_frames(&h, size) else {
                rejected = true;
                continue;
            };
            if self.model.count == NOTES {
                full = true;
                continue;
            }
            let memo = &mut self.model.notes[self.model.count];
            memo.title.set(title).map_err(|_| os::INVALID)?;
            memo.frames = frames;
            self.model.count += 1;
        }
        // Stable ordering survives directory enumeration and native restarts.
        self.model.notes[..self.model.count]
            .sort_unstable_by(|a, b| a.title.as_str().cmp(b.title.as_str()));
        self.message(if full || self.model.count == NOTES {
            "Library full: 64 notes / 1024 entries. Manage files before recording."
        } else if rejected {
            "Skipped invalid WAV or unfinished .pending files; inspect folder in Files."
        } else {
            "Mic off. R record; Space play/pause; / search. Local WAV."
        });
        Ok(())
    }
    fn check_storage() -> os::Result<()> {
        // Existing-source/destination NOREPLACE checks support/permissions without mutation.
        match os::rename_no_replace(ROOT, ROOT) {
            Err(os::EXISTS) => Ok(()),
            Err(e) => Err(e),
            Ok(()) => Err(os::INVALID),
        }
    }
    fn storage_capacity() -> os::Result<usize> {
        let now = os::monotonic_ms()?;
        for nonce in 0..8 {
            let mut path = Text::<127>::default();
            write!(path, "{ROOT}/capacity-{now}-{nonce}.pending").map_err(|_| os::TOO_LARGE)?;
            let file = match os::open_mode(
                path.as_str(),
                os::OPEN_CREATE | os::OPEN_WRITE | os::OPEN_EXCLUSIVE,
                0o600,
            ) {
                Ok(fd) => File(fd),
                Err(os::EXISTS) => continue,
                Err(e) => return Err(e),
            };
            // FILE_LIMIT rejects directories; query only our exclusively created file.
            let capacity = os::file_limit(path.as_str());
            drop(file);
            let cleanup = os::unlink(path.as_str());
            if let Err(e) = cleanup {
                os::eprintln!("voice-memos: capacity probe cleanup {}", e);
            }
            let capacity = capacity?;
            cleanup?;
            return Ok(capacity);
        }
        Err(os::EXISTS)
    }
    fn stop_playback(&mut self) {
        self.output = None;
        self.playback = None;
        self.queued = 0;
        self.sent = 0;
        self.draining = false;
        if matches!(self.model.mode, Mode::Playing | Mode::PlaybackPaused) {
            self.model.mode = Mode::Idle;
        }
    }
    fn release_capture(&mut self) -> os::Result<()> {
        if let Some(capture) = self.capture.take() {
            capture.close()?;
        }
        Ok(())
    }
    fn selected_file(&self) -> os::Result<File> {
        let index = self.model.selected.ok_or(os::NOT_FOUND)?;
        let file = File::open(
            path(self.model.notes[index].title.as_str())
                .map_err(|_| os::INVALID)?
                .as_str(),
            os::OPEN_READ,
        )?;
        let mut h = [0; HEADER];
        file.read_exact(&mut h)?;
        let frames = wav_frames(&h, os::control::fstat(file.0)?.size).ok_or(os::INVALID)?;
        if frames != self.model.notes[index].frames {
            return Err(os::BUSY);
        }
        Ok(file)
    }
    fn select(&mut self, index: usize) -> os::Result<()> {
        if index >= self.model.count || self.draft.is_some() {
            return Err(os::INVALID);
        }
        self.stop_playback();
        self.scanner = None;
        self.model.selected = Some(index);
        self.model.position = 0;
        self.model.wave = Waveform::default();
        self.scanner = Some(self.selected_file()?);
        self.scan_left = self.model.notes[index].frames;
        self.message("Mic off. Waveform from saved PCM; Play opens audio output.");
        Ok(())
    }
    fn start(&mut self) -> os::Result<()> {
        if self.draft.is_some() || self.model.count == NOTES {
            return Err(os::TOO_LARGE);
        }
        Self::check_storage()?;
        self.stop_playback();
        self.scanner = None;
        let limit = frame_limit(Self::storage_capacity()?);
        if limit == 0 {
            return Err(os::TOO_LARGE);
        }
        // Open before creating a draft: BUSY must not disturb another WM client's lease.
        let capture = os::audio::Capture::open(os::CAPTURE_MICROPHONE)?;
        let mut temporary = Text::<127>::default();
        write!(temporary, "{ROOT}/memo-{}.pending", os::monotonic_ms()?)
            .map_err(|_| os::TOO_LARGE)?;
        os::create(temporary.as_str(), false)?;
        let result = (|| {
            let file = File::open(temporary.as_str(), os::OPEN_WRITE)?;
            os::chmod_fd(file.0, 0o600)?;
            os::write_all(file.0, &wav_header(0).ok_or(os::INVALID)?)?;
            Ok(file)
        })();
        let file = match result {
            Ok(file) => file,
            Err(e) => {
                if let Err(cleanup) = os::unlink(temporary.as_str()) {
                    os::eprintln!("voice-memos: draft cleanup {}", cleanup);
                }
                return Err(e);
            }
        };
        self.draft = Some(Draft {
            file,
            path: temporary,
            bytes: 0,
        });
        self.capture = Some(capture);
        self.packet = os::AudioPacket::EMPTY;
        self.model.mode = Mode::Recording;
        self.model.frames = 0;
        self.model.position = 0;
        self.model.level = 0;
        self.model.limit = limit;
        self.model.wave = Waveform::default();
        self.last_data = os::monotonic_ms()?;
        self.message("MIC ON / AC97. Space pauses; S saves. Cancel discards.");
        Ok(())
    }
    fn capture_packet(&mut self, now: u64) -> os::Result<bool> {
        self.capture
            .as_ref()
            .ok_or(os::INVALID)?
            .read(&mut self.packet)?;
        if self.packet.frames > 1024 {
            return Err(os::INVALID);
        }
        if self.packet.dropped_frames != 0 || self.packet.overruns != 0 {
            return Err(os::UNAVAILABLE);
        }
        if self.packet.frames == 0 {
            return Ok(false);
        }
        if self.packet.source != os::CAPTURE_MICROPHONE {
            return Err(os::INVALID);
        }
        let frames = self
            .packet
            .frames
            .min(self.model.limit.saturating_sub(self.model.frames));
        if frames == 0 {
            return Ok(false);
        }
        self.last_data = now;
        let n = frames as usize * 2;
        for (i, sample) in self.packet.samples[..n].iter().enumerate() {
            self.bytes[i * 2..i * 2 + 2].copy_from_slice(&sample.to_le_bytes());
        }
        let draft = self.draft.as_mut().ok_or(os::INVALID)?;
        let mut written = 0;
        while written < n * 2 {
            let count = os::write_fd(draft.file.0, &self.bytes[written..n * 2])?;
            if count == 0 {
                return Err(os::DISK_IO);
            }
            written += count;
            draft.bytes += count as u64;
            self.model.frames = draft.bytes / 4;
        }
        self.model.wave.push(&self.packet.samples[..n]);
        self.model.level = self.packet.samples[..n]
            .iter()
            .map(|s| s.unsigned_abs())
            .max()
            .unwrap_or(0);
        Ok(true)
    }
    fn pause(&mut self) -> os::Result<()> {
        if self.model.mode == Mode::Recording {
            // Bounded drain of packets already available, then release the microphone.
            let now = os::monotonic_ms()?;
            for _ in 0..8 {
                if self.model.frames >= self.model.limit || !self.capture_packet(now)? {
                    break;
                }
            }
            self.release_capture()?;
            self.model.mode = Mode::Paused;
            self.model.level = 0;
            self.message("Mic released. Resume may be busy; Save keeps captured samples only.");
        } else if self.model.mode == Mode::Paused {
            if self.model.frames >= self.model.limit {
                return Err(os::TOO_LARGE);
            }
            let draft = self.draft.as_mut().ok_or(os::INVALID)?;
            // A failed short write may have left an incomplete stereo frame.
            let bytes = draft.bytes / 4 * 4;
            let result = unsafe {
                os::raw_syscall(os::FD_TRUNCATE, draft.file.0, HEADER as u64 + bytes, 0, 0)
            };
            if result < 0 {
                return Err(result);
            }
            draft.bytes = bytes;
            draft.file.seek(HEADER as u64 + bytes)?;
            self.packet = os::AudioPacket::EMPTY;
            self.capture = Some(os::audio::Capture::open(os::CAPTURE_MICROPHONE)?);
            self.last_data = os::monotonic_ms()?;
            self.model.mode = Mode::Recording;
            self.message("MIC ON / AC97. Pause gaps are excluded, never synthesized.");
        }
        Ok(())
    }
    fn save(&mut self) -> os::Result<()> {
        if self.model.mode == Mode::Recording {
            self.pause()?;
        }
        self.release_capture()?;
        let draft = self.draft.as_ref().ok_or(os::INVALID)?;
        let frames = draft.bytes / 4;
        if frames == 0 {
            return Err(os::INVALID);
        }
        let length = HEADER as u64 + frames * 4;
        let result = unsafe { os::raw_syscall(os::FD_TRUNCATE, draft.file.0, length, 0, 0) };
        if result < 0 {
            return Err(result);
        }
        draft.file.seek(0)?;
        os::write_all(draft.file.0, &wav_header(frames).ok_or(os::TOO_LARGE)?)?;
        os::storage_flush()?;
        let mut title = Text::<40>::default();
        let mut destination = None;
        for number in 1..=4096 {
            title.set("").unwrap();
            write!(title, "Recording {number}").unwrap();
            let candidate = path(title.as_str()).map_err(|_| os::INVALID)?;
            match os::rename_no_replace(draft.path.as_str(), candidate.as_str()) {
                Ok(()) => {
                    destination = Some(candidate);
                    break;
                }
                Err(os::EXISTS) => continue,
                Err(e) => return Err(e),
            }
        }
        destination.ok_or(os::TOO_LARGE)?;
        self.committed = true;
        // Rename has committed. Do not retry by creating a second recording if flush fails.
        self.draft = None;
        self.model.mode = Mode::Idle;
        let flushed = os::storage_flush();
        self.load()?;
        if let Some(index) = self.model.notes[..self.model.count]
            .iter()
            .position(|m| m.title.as_str() == title.as_str())
        {
            self.select(index)?;
        }
        self.model.query.set("").unwrap();
        flushed?;
        self.message("Saved WAV locally. Mic off. Select and Play to listen.");
        Ok(())
    }
    fn discard(&mut self) -> os::Result<()> {
        self.release_capture()?;
        self.model.level = 0;
        self.model.mode = if self.draft.is_some() {
            Mode::Paused
        } else {
            Mode::Idle
        };
        if let Some(draft) = &self.draft {
            os::unlink(draft.path.as_str())?;
        }
        self.draft = None;
        self.model.mode = Mode::Idle;
        self.model.edit = Edit::None;
        self.model.frames = 0;
        self.model.selected = None;
        self.model.wave = Waveform::default();
        os::storage_flush()?;
        self.message("Recording discarded. Microphone off.");
        Ok(())
    }
    fn play(&mut self) -> os::Result<()> {
        if self.draft.is_some() {
            return Err(os::BUSY);
        }
        if self.model.mode == Mode::Playing {
            self.output
                .as_ref()
                .ok_or(os::INVALID)?
                .control(os::AUDIO_PAUSE, 0)?;
            self.model.mode = Mode::PlaybackPaused;
        } else if self.model.mode == Mode::PlaybackPaused {
            self.output
                .as_ref()
                .ok_or(os::INVALID)?
                .control(os::AUDIO_PLAY, 0)?;
            self.model.mode = Mode::Playing;
        } else {
            let file = self.selected_file()?;
            let output = os::audio::Output::open()?;
            self.output = Some(output);
            self.playback = Some(file);
            self.read_frames = 0;
            self.queued = 0;
            self.sent = 0;
            self.draining = false;
            self.model.position = 0;
            self.model.mode = Mode::Playing;
        }
        self.message("Local WAV playback. Microphone off.");
        Ok(())
    }
    fn playback_tick(&mut self) -> os::Result<()> {
        let index = self.model.selected.ok_or(os::NOT_FOUND)?;
        let total = self.model.notes[index].frames;
        let output = self.output.as_ref().ok_or(os::INVALID)?;
        let status = output.status()?;
        if status.flags & os::AUDIO_FAILED != 0 {
            return Err(if status.error < 0 {
                status.error
            } else {
                os::UNAVAILABLE
            });
        }
        self.model.position = status.played_frames.min(total);
        if status.flags & os::AUDIO_DRAINED != 0 && self.draining {
            self.stop_playback();
            self.message("Playback ended. Microphone off.");
            return Ok(());
        }
        for _ in 0..8 {
            if self.sent == self.queued {
                if self.read_frames == total {
                    break;
                }
                let frames = (total - self.read_frames).min(1024) as usize;
                let n = frames * 4;
                self.playback
                    .as_ref()
                    .ok_or(os::INVALID)?
                    .read_exact(&mut self.bytes[..n])?;
                for (i, pair) in self.bytes[..n].chunks_exact(2).enumerate() {
                    self.pcm[i] = i16::from_le_bytes([pair[0], pair[1]]);
                }
                self.queued = frames * 2;
                self.sent = 0;
                self.read_frames += frames as u64;
            }
            let n = match output.write(&self.pcm[self.sent..self.queued]) {
                Ok(n) => n,
                Err(os::WOULD_BLOCK) => break,
                Err(e) => return Err(e),
            };
            if n == 0 {
                break;
            }
            if n % 2 != 0 || n > self.queued - self.sent {
                return Err(os::INVALID);
            }
            self.sent += n;
        }
        if status.flags & os::AUDIO_RUNNING == 0
            && (self.read_frames != 0 || status.queued_frames != 0)
        {
            output.control(os::AUDIO_PLAY, 0)?;
        }
        if self.read_frames == total && self.sent == self.queued && !self.draining {
            output.control(os::AUDIO_DRAIN, 0)?;
            self.draining = true;
        }
        Ok(())
    }
    fn scan_tick(&mut self) -> os::Result<()> {
        if let Some(file) = &self.scanner {
            let frames = self.scan_left.min(1024) as usize;
            file.read_exact(&mut self.bytes[..frames * 4])?;
            for (i, pair) in self.bytes[..frames * 4].chunks_exact(2).enumerate() {
                self.pcm[i] = i16::from_le_bytes([pair[0], pair[1]]);
            }
            self.model.wave.push(&self.pcm[..frames * 2]);
            self.scan_left -= frames as u64;
            if self.scan_left == 0 {
                self.scanner = None;
            }
        }
        Ok(())
    }
    fn confirm(&mut self) -> os::Result<()> {
        match self.model.edit {
            Edit::Discard => self.discard()?,
            Edit::Delete => {
                let index = self.model.selected.ok_or(os::NOT_FOUND)?;
                let source =
                    path(self.model.notes[index].title.as_str()).map_err(|_| os::INVALID)?;
                self.stop_playback();
                self.scanner = None;
                os::unlink(source.as_str())?;
                self.committed = true;
                let flushed = os::storage_flush();
                self.model.edit = Edit::None;
                self.load()?;
                flushed?;
                self.message("Recording deleted permanently.");
            }
            Edit::Rename => {
                let index = self.model.selected.ok_or(os::NOT_FOUND)?;
                let source =
                    path(self.model.notes[index].title.as_str()).map_err(|_| os::INVALID)?;
                let dest = path(self.model.entry.as_str()).map_err(|_| os::INVALID)?;
                self.stop_playback();
                self.scanner = None;
                if source.as_str() != dest.as_str() {
                    os::rename_no_replace(source.as_str(), dest.as_str())?;
                    self.committed = true;
                }
                let flushed = os::storage_flush();
                self.model.edit = Edit::None;
                self.load()?;
                if let Some(i) = self.model.notes[..self.model.count]
                    .iter()
                    .position(|m| m.title.as_str() == self.model.entry.as_str())
                {
                    self.select(i)?;
                }
                flushed?;
                self.message("Recording renamed. Audio samples unchanged.");
            }
            _ => (),
        }
        Ok(())
    }
    pub fn action(&mut self, action: Action, rows: usize) {
        self.committed = false;
        if self.model.edit == Edit::Search && !matches!(action, Action::None | Action::Search) {
            self.model.edit = Edit::None;
        }
        let result = match action {
            Action::Record => self.start(),
            Action::Pause => self.pause(),
            Action::Save => self.save(),
            Action::Cancel => {
                if self.model.mode == Mode::Recording {
                    if let Err(e) = self.pause() {
                        self.fail(e);
                    }
                }
                self.model.edit = Edit::Discard;
                Ok(())
            }
            Action::Play => self.play(),
            Action::Select(i) => self.select(i),
            Action::Rename if !self.model.drafting() => {
                if let Some(i) = self.model.selected {
                    self.model.entry = self.model.notes[i].title.clone();
                    self.model.edit = Edit::Rename;
                    self.replace_entry = true;
                    self.message("Enter 1-40 ASCII characters; no slash, backslash or colon. Enter confirms.");
                }
                Ok(())
            }
            Action::Delete if !self.model.drafting() => {
                if self.model.selected.is_some() {
                    self.model.edit = Edit::Delete;
                }
                Ok(())
            }
            Action::Confirm => self.confirm(),
            Action::Dismiss => {
                self.model.edit = Edit::None;
                Ok(())
            }
            Action::Search => {
                self.model.edit = Edit::Search;
                Ok(())
            }
            Action::Page(down) => {
                self.model.offset = if down {
                    self.model.offset.saturating_add(rows.max(1))
                } else {
                    self.model.offset.saturating_sub(rows.max(1))
                }
                .min(self.model.matching().count().saturating_sub(rows.max(1)));
                Ok(())
            }
            _ => Ok(()),
        };
        if let Err(e) = result {
            self.fail(e);
        }
        self.dirty = true;
    }
    pub fn key(&mut self, code: u16, bytes: &[u8], r: Rect) {
        if self.model.edit == Edit::Rename
            && self.replace_entry
            && bytes
                .iter()
                .any(|b| (32..127).contains(b) || *b == 8 || *b == 127)
        {
            self.model.entry.set("").unwrap();
            self.replace_entry = false;
        }
        let action = self.model.key(code, bytes);
        self.action(action, Model::visible_rows(r));
    }
    pub fn click(&mut self, r: Rect, x: i32, y: i32) {
        let action = self.model.click(r, x, y);
        self.action(action, Model::visible_rows(r));
    }
    pub fn service(&mut self, now: u64) {
        self.committed = false;
        let active = self.model.mode != Mode::Idle || self.scanner.is_some();
        let result = (|| {
            if self.model.mode == Mode::Recording {
                for _ in 0..8 {
                    if self.model.frames >= self.model.limit || !self.capture_packet(now)? {
                        break;
                    }
                }
                if self.model.frames >= self.model.limit {
                    self.release_capture()?;
                    self.model.mode = Mode::Paused;
                    self.model.level = 0;
                    self.save()?;
                    self.message("FS/WAV capacity reached. Recording saved. Microphone off.");
                } else if now.saturating_sub(self.last_data) > 3000 {
                    return Err(os::TIMED_OUT);
                }
            }
            if self.model.mode == Mode::Playing {
                self.playback_tick()?;
            }
            if !self.model.drafting() {
                self.scan_tick()?;
            }
            Ok(())
        })();
        if let Err(e) = result {
            self.fail(e);
        }
        if active && now.saturating_sub(self.last_ui) >= 100 {
            self.dirty = true;
            self.last_ui = now;
        }
    }
    pub fn take_dirty(&mut self) -> bool {
        core::mem::take(&mut self.dirty)
    }
    pub fn close(&mut self) -> bool {
        if let Err(e) = self.release_capture() {
            self.fail(e);
            return false;
        }
        self.stop_playback();
        self.scanner = None;
        if self.draft.is_some() {
            self.model.mode = Mode::Paused;
            self.model.level = 0;
            self.model.edit = Edit::Discard;
            self.message(
                "Mic off. Cancel this dialog, then Save; or confirm discard before closing.",
            );
            false
        } else {
            true
        }
    }
}
impl Drop for Client {
    fn drop(&mut self) {
        self.capture = None;
        self.stop_playback();
        self.scanner = None;
        // Desktop shutdown must release every handle even if disk cleanup fails.
        if let Some(draft) = self.draft.take() {
            let path = draft.path.clone();
            drop(draft);
            if let Err(e) = os::unlink(path.as_str()) {
                os::eprintln!("voice-memos: discarded draft cleanup {}", e);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::boxed::Box;
    fn client() -> Box<Client> {
        let mut p = Box::<Client>::new_uninit();
        unsafe {
            Client::init_at(p.as_mut_ptr());
            p.assume_init()
        }
    }
    fn act(c: &mut Client, action: Action) {
        c.action(action, 5);
    }
    #[test]
    fn host_capacity_queries_owned_regular_files_not_the_directory() {
        os::reset();
        let mut c = client();
        assert_eq!(c.model.limit, frame_limit(2 * 1024 * 1024));
        assert_eq!(os::open_fds(), 0);
        assert!(os::with(|s| s.files.is_empty() && s.capture_attempts == 0));
        assert!(os::with(|s| !s.capacity_queries.is_empty()
            && s.capacity_queries.iter().all(|(_, regular)| *regular)));
        assert_eq!(os::file_limit(ROOT), Err(os::IS_DIR));
        assert_eq!(os::file_limit("/missing/probe"), Err(os::NOT_FOUND));
        os::with(|s| {
            s.capacity_queries.clear();
            s.limit = HEADER + 64 * 4;
        });
        act(&mut c, Action::Record);
        assert_eq!(c.model.limit, 64);
        assert_eq!(c.model.mode, Mode::Recording);
        assert!(os::with(|s| s.capacity_queries.iter().all(|(_, regular)| *regular)));
        drop(c);
        assert_eq!(os::open_fds(), 0);
        assert!(os::with(|s| s.files.is_empty() && !s.input_owned));
    }
    #[test]
    fn host_capacity_probe_failures_prevent_microphone_acquisition() {
        for failure in 0..3 {
            os::reset();
            let mut c = client();
            os::with(|s| match failure {
                0 => s.create_error = Some(os::DISK_IO),
                1 => s.capacity_error = Some(os::DISK_IO),
                _ => s.unlink_error = Some(os::DISK_IO),
            });
            act(&mut c, Action::Record);
            assert!(c.model.status.as_str().contains("(-81). Mic off"));
            assert!(c.draft.is_none());
            assert!(os::with(|s| s.capture_attempts == 0 && !s.input_owned));
            assert_eq!(os::with(|s| s.files.len()), usize::from(failure == 2));
            drop(c);
            assert_eq!(os::open_fds(), 0);
        }
    }
    #[test]
    fn host_capacity_probe_collisions_preserve_existing_files_and_remain_bounded() {
        for count in [1, 8] {
            os::reset();
            os::create(ROOT, true).unwrap();
            os::with(|s| {
                for nonce in 0..count {
                    s.files.insert(
                        std::format!("{ROOT}/capacity-{}-{nonce}.pending", s.now),
                        std::vec![1, 2, 3],
                    );
                }
            });
            let existing = os::with(|s| s.files.clone());
            let c = client();
            if count == 1 {
                assert_eq!(c.model.limit, frame_limit(2 * 1024 * 1024));
            } else {
                assert_eq!(c.model.limit, 0);
                assert!(c.model.status.as_str().contains("(-7). Mic off"));
            }
            assert_eq!(os::with(|s| s.files.clone()), existing);
            assert!(os::with(|s| s.capture_attempts == 0));
            drop(c);
            assert_eq!(os::open_fds(), 0);
        }
    }
    #[test]
    fn host_fixture_capture_pause_busy_resume_save_restart_and_playback() {
        os::reset();
        let mut c = client();
        assert!(!os::with(|s| s.input_owned || s.output_owned));
        act(&mut c, Action::Record);
        os::fixture_pcm(480);
        c.service(100);
        assert_eq!(c.model.frames, 480);
        assert_eq!(c.model.wave.at(0), 3210);
        act(&mut c, Action::Pause);
        assert!(!os::with(|s| s.input_owned));
        let foreign = os::audio::Capture::open(os::CAPTURE_MICROPHONE).unwrap();
        act(&mut c, Action::Pause);
        assert_eq!(c.model.mode, Mode::Paused);
        assert!(os::with(|s| s.input_owned));
        drop(foreign);
        act(&mut c, Action::Pause);
        os::fixture_pcm(240);
        c.service(200);
        act(&mut c, Action::Save);
        assert_eq!(c.model.count, 1);
        assert_eq!(c.model.notes[0].frames, 720);
        assert!(!os::with(|s| s.input_owned));
        drop(c);
        assert_eq!(os::open_fds(), 0);
        let mut c = client();
        assert_eq!(c.model.count, 1);
        act(&mut c, Action::Select(0));
        act(&mut c, Action::Play);
        c.service(300);
        assert!(os::with(|s| s.running && s.draining));
        assert_eq!(os::with(|s| s.output_samples.len()), 1440);
        act(&mut c, Action::Play);
        assert_eq!(c.model.mode, Mode::PlaybackPaused);
        act(&mut c, Action::Play);
        os::with(|s| s.played = 720);
        c.service(400);
        assert_eq!(c.model.mode, Mode::Idle);
        assert!(!os::with(|s| s.output_owned));
        os::with(|s| {
            let wav = s.files.values().next().unwrap();
            assert_eq!(wav_frames(&wav[..HEADER], wav.len() as u64), Some(720));
            assert_eq!(&wav[44..48], &[0x2e, 0xfb, 0x8a, 0x0c]);
        });
    }
    #[test]
    fn host_capacity_autosaves_without_extra_frames_and_close_requires_discard() {
        os::reset();
        os::with(|s| s.limit = 44 + 4800 * 4);
        let mut c = client();
        act(&mut c, Action::Record);
        for _ in 0..5 {
            os::fixture_pcm(1024);
        }
        c.service(100);
        assert_eq!(c.model.count, 1);
        assert_eq!(c.model.notes[0].frames, 4800);
        assert!(c.model.status.as_str().contains("capacity reached"));
        os::with(|s| s.now += 1);
        act(&mut c, Action::Record);
        os::fixture_pcm(10);
        c.service(200);
        assert!(!c.close());
        assert!(!os::with(|s| s.input_owned));
        assert_eq!(c.model.edit as u8, Edit::Discard as u8);
        act(&mut c, Action::Dismiss);
        assert!(c.draft.is_some());
        assert!(!c.close());
        act(&mut c, Action::Confirm);
        assert!(c.close());
        assert_eq!(os::with(|s| s.files.len()), 1);
        drop(c);
        assert_eq!(os::open_fds(), 0);
    }
    #[test]
    fn host_write_failure_preserves_complete_frames_retry_and_confirmed_delete_rename() {
        os::reset();
        let mut c = client();
        act(&mut c, Action::Record);
        os::with(|s| s.write_budget = Some(7));
        os::fixture_pcm(100);
        c.service(100);
        assert_eq!(c.model.mode, Mode::Paused);
        assert_eq!(c.model.frames, 1);
        assert!(!os::with(|s| s.input_owned));
        os::with(|s| s.write_budget = None);
        act(&mut c, Action::Save);
        assert_eq!(c.model.notes[0].frames, 1);
        act(&mut c, Action::Rename);
        c.model.entry.set("A real title").unwrap();
        act(&mut c, Action::Confirm);
        assert_eq!(c.model.notes[0].title.as_str(), "A real title");
        act(&mut c, Action::Delete);
        assert_eq!(os::with(|s| s.files.len()), 1);
        act(&mut c, Action::Dismiss);
        assert_eq!(os::with(|s| s.files.len()), 1);
        act(&mut c, Action::Delete);
        act(&mut c, Action::Confirm);
        assert_eq!(c.model.count, 0);
        assert_eq!(os::with(|s| s.files.len()), 0);
        drop(c);
        assert_eq!(os::open_fds(), 0);
    }
    #[test]
    fn host_no_data_loss_and_foreign_output_are_not_success() {
        os::reset();
        let mut c = client();
        let foreign = os::audio::Capture::open(os::CAPTURE_MICROPHONE).unwrap();
        act(&mut c, Action::Record);
        assert!(c.draft.is_none());
        assert!(os::with(|s| s.input_owned));
        drop(foreign);
        act(&mut c, Action::Record);
        c.service(100);
        assert_eq!(c.model.mode, Mode::Recording);
        c.service(4001);
        assert_eq!(c.model.mode, Mode::Paused);
        assert_eq!(c.model.frames, 0);
        act(&mut c, Action::Save);
        assert_eq!(c.model.count, 0);
        act(&mut c, Action::Cancel);
        act(&mut c, Action::Confirm);
        os::with(|s| s.now += 1);
        act(&mut c, Action::Record);
        os::fixture_pcm(10);
        c.service(4100);
        os::with(|s| {
            let mut p = os::AudioPacket::EMPTY;
            p.dropped_frames = 99;
            s.packets.push_back(p);
        });
        c.service(4200);
        assert_eq!(c.model.mode, Mode::Paused);
        assert!(c.model.status.as_str().contains("99 frames"));
        act(&mut c, Action::Save);
        let foreign = os::audio::Output::open().unwrap();
        act(&mut c, Action::Play);
        assert_eq!(c.model.mode, Mode::Idle);
        assert!(os::with(|s| s.output_owned));
        drop(c);
        assert!(os::with(|s| s.output_owned));
        drop(foreign);
        assert_eq!(os::open_fds(), 0);
    }
    #[test]
    fn host_flush_failures_never_claim_saved_or_duplicate_committed_note() {
        os::reset();
        let mut c = client();
        act(&mut c, Action::Record);
        os::fixture_pcm(200);
        c.service(100);
        os::with(|s| s.flush_failure = true);
        act(&mut c, Action::Save);
        assert!(c.draft.is_some());
        assert_eq!(c.model.count, 0);
        assert!(!os::with(|s| s.input_owned));
        os::with(|s| {
            s.flush_failure = false;
            s.flush_failure_at = Some(s.flushes + 2);
        });
        act(&mut c, Action::Save);
        assert!(c.draft.is_none());
        assert_eq!(c.model.count, 1);
        assert!(c.model.status.as_str().contains("Durability unconfirmed"));
        act(&mut c, Action::Save);
        assert_eq!(os::with(|s| s.files.len()), 1);
        drop(c);
        assert_eq!(os::open_fds(), 0);
    }
    #[test]
    fn host_legacy_filesystem_is_rejected_before_microphone_acquisition() {
        os::reset();
        os::with(|s| s.legacy_fs = true);
        let mut c = client();
        assert!(c
            .model
            .status
            .as_str()
            .contains("Filesystem v4/v5 required"));
        act(&mut c, Action::Record);
        assert!(c.draft.is_none());
        assert!(!os::with(|s| s.input_owned));
        assert_eq!(os::with(|s| s.capture_attempts), 0);
        assert_eq!(os::with(|s| s.files.len()), 0);
    }
}
