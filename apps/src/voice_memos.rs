//! Bounded Voice Memos model and original dark client rendering.
use crate::{desktop::Text, wm::Rect};
use core::fmt::Write;

pub const RATE: u64 = 48_000;
pub const HEADER: usize = 44;
pub const MAX_FRAMES: u64 = (u32::MAX as u64 - 36) / 4;
pub const NOTES: usize = 64;
pub const BINS: usize = 160;
pub const ROOT: &str = "/data/voice-memos";

pub fn frame_limit(file_bytes: usize) -> u64 {
    ((file_bytes.saturating_sub(HEADER) / 4) as u64).min(MAX_FRAMES)
}
pub fn title_valid(title: &str) -> bool {
    !title.is_empty()
        && title.len() <= 40
        && title.trim() == title
        && !matches!(title, "." | "..")
        && title
            .bytes()
            .all(|b| (32..127).contains(&b) && !b"/\\:".contains(&b))
}
pub fn path(title: &str) -> Result<Text<127>, core::fmt::Error> {
    if !title_valid(title) {
        return Err(core::fmt::Error);
    }
    let mut value = Text::default();
    write!(value, "{ROOT}/{title}.wav")?;
    Ok(value)
}
pub fn wav_header(frames: u64) -> Option<[u8; HEADER]> {
    let bytes = u32::try_from(frames.checked_mul(4)?).ok()?;
    let mut h = [0; HEADER];
    h[..4].copy_from_slice(b"RIFF");
    h[4..8].copy_from_slice(&bytes.checked_add(36)?.to_le_bytes());
    h[8..16].copy_from_slice(b"WAVEfmt ");
    h[16..20].copy_from_slice(&16u32.to_le_bytes());
    h[20..22].copy_from_slice(&1u16.to_le_bytes());
    h[22..24].copy_from_slice(&2u16.to_le_bytes());
    h[24..28].copy_from_slice(&(RATE as u32).to_le_bytes());
    h[28..32].copy_from_slice(&(RATE as u32 * 4).to_le_bytes());
    h[32..34].copy_from_slice(&4u16.to_le_bytes());
    h[34..36].copy_from_slice(&16u16.to_le_bytes());
    h[36..40].copy_from_slice(b"data");
    h[40..44].copy_from_slice(&bytes.to_le_bytes());
    Some(h)
}
/// Only this app's canonical uncompressed stereo WAV layout is accepted.
pub fn wav_frames(h: &[u8], file_size: u64) -> Option<u64> {
    if h.len() != HEADER || file_size < HEADER as u64 {
        return None;
    }
    let bytes = u32::from_le_bytes(h[40..44].try_into().ok()?) as u64;
    let frames = bytes / 4;
    if bytes == 0
        || bytes % 4 != 0
        || bytes + HEADER as u64 != file_size
        || frames > MAX_FRAMES
        || wav_header(frames)?.as_slice() != h
    {
        return None;
    }
    Some(frames)
}
pub fn time(frames: u64) -> Text<24> {
    let ms = frames * 1000 / RATE;
    let mut t = Text::default();
    write!(
        t,
        "{:02}:{:02}.{:01}",
        ms / 60_000,
        ms / 1000 % 60,
        ms / 100 % 10
    )
    .expect("bounded time");
    t
}

#[derive(Clone, Default)]
pub struct Memo {
    pub title: Text<40>,
    pub frames: u64,
}
#[derive(Clone)]
pub struct Waveform {
    peaks: [u16; BINS],
    count: usize,
    span: u64,
    used: u64,
    peak: u16,
}
impl Default for Waveform {
    fn default() -> Self {
        Self {
            peaks: [0; BINS],
            count: 0,
            span: 480,
            used: 0,
            peak: 0,
        }
    }
}
impl Waveform {
    pub fn push(&mut self, pcm: &[i16]) {
        for pair in pcm.chunks_exact(2) {
            if self.count == BINS {
                for i in 0..BINS / 2 {
                    self.peaks[i] = self.peaks[i * 2].max(self.peaks[i * 2 + 1]);
                }
                self.count = BINS / 2;
                self.span *= 2;
            }
            self.peak = self
                .peak
                .max(pair[0].unsigned_abs())
                .max(pair[1].unsigned_abs());
            self.used += 1;
            if self.used == self.span {
                self.peaks[self.count] = self.peak;
                self.count += 1;
                self.used = 0;
                self.peak = 0;
            }
        }
    }
    pub fn len(&self) -> usize {
        self.count + usize::from(self.used != 0)
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn at(&self, index: usize) -> u16 {
        if index < self.count {
            self.peaks[index]
        } else if index == self.count && self.used != 0 {
            self.peak
        } else {
            0
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Idle,
    Recording,
    Paused,
    Playing,
    PlaybackPaused,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Edit {
    None,
    Search,
    Rename,
    Delete,
    Discard,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    None,
    Record,
    Pause,
    Save,
    Cancel,
    Play,
    Rename,
    Delete,
    Confirm,
    Dismiss,
    Select(usize),
    Page(bool),
    Search,
}
pub struct Model {
    pub notes: [Memo; NOTES],
    pub count: usize,
    pub selected: Option<usize>,
    pub offset: usize,
    pub query: Text<40>,
    pub entry: Text<40>,
    pub edit: Edit,
    pub mode: Mode,
    pub frames: u64,
    pub position: u64,
    pub limit: u64,
    pub level: u16,
    pub wave: Waveform,
    pub status: Text<160>,
}
impl Default for Model {
    fn default() -> Self {
        let mut status = Text::default();
        status
            .set("Microphone off. Click Record to start. Local WAV files only.")
            .unwrap();
        Self {
            notes: core::array::from_fn(|_| Memo::default()),
            count: 0,
            selected: None,
            offset: 0,
            query: Text::default(),
            entry: Text::default(),
            edit: Edit::None,
            mode: Mode::Idle,
            frames: 0,
            position: 0,
            limit: 0,
            level: 0,
            wave: Waveform::default(),
            status,
        }
    }
}
impl Model {
    pub fn drafting(&self) -> bool {
        matches!(self.mode, Mode::Recording | Mode::Paused)
    }
    pub fn modal(&self) -> bool {
        matches!(self.edit, Edit::Rename | Edit::Delete | Edit::Discard)
    }
    pub fn matching(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.count).filter(|i| {
            let q = self.query.as_str().as_bytes();
            q.is_empty()
                || self.notes[*i]
                    .title
                    .as_str()
                    .as_bytes()
                    .windows(q.len())
                    .any(|s| s.eq_ignore_ascii_case(q))
        })
    }
    pub fn visible_rows(r: Rect) -> usize {
        ((r.h - 202).max(0) / 58) as usize
    }
    pub fn click(&self, r: Rect, x: i32, y: i32) -> Action {
        let l = Layout::new(r);
        if self.modal() {
            if l.confirm.contains(x, y) {
                return Action::Confirm;
            }
            if l.dismiss.contains(x, y) {
                return Action::Dismiss;
            }
            return Action::None;
        }
        if l.search.contains(x, y) {
            return Action::Search;
        }
        if l.record.contains(x, y) && !self.drafting() {
            return Action::Record;
        }
        if self.drafting() {
            for (i, action) in [Action::Pause, Action::Save, Action::Cancel]
                .into_iter()
                .enumerate()
            {
                if l.control(i).contains(x, y) {
                    return action;
                }
            }
        } else {
            if l.control(0).contains(x, y) {
                return Action::Play;
            }
            if l.control(1).contains(x, y) {
                return Action::Rename;
            }
            if l.control(2).contains(x, y) {
                return Action::Delete;
            }
            for (row, index) in self
                .matching()
                .skip(self.offset)
                .take(Self::visible_rows(r))
                .enumerate()
            {
                if l.item(row).contains(x, y) {
                    return Action::Select(index);
                }
            }
        }
        if l.page(false).contains(x, y) {
            return Action::Page(false);
        }
        if l.page(true).contains(x, y) {
            return Action::Page(true);
        }
        Action::None
    }
    pub fn key(&mut self, code: u16, bytes: &[u8]) -> Action {
        if bytes == b"\x1b" {
            self.edit = Edit::None;
            return Action::Dismiss;
        }
        if self.edit != Edit::None {
            if matches!(bytes, b"\r" | b"\n") {
                if self.edit == Edit::Search {
                    self.edit = Edit::None;
                    return Action::None;
                }
                return Action::Confirm;
            }
            if matches!(self.edit, Edit::Search | Edit::Rename) {
                let text = if self.edit == Edit::Search {
                    &mut self.query
                } else {
                    &mut self.entry
                };
                for &byte in bytes {
                    if byte == 8 || byte == 127 {
                        text.pop();
                    } else if (32..127).contains(&byte) && !text.push(byte) {
                        self.status.set("Text limit: 40 ASCII characters.").unwrap();
                    }
                }
                self.offset = 0;
            }
            return Action::None;
        }
        match bytes {
            b"/" => Action::Search,
            b"r" | b"R" if !self.drafting() => Action::Record,
            b" " if self.drafting() => Action::Pause,
            b" " => Action::Play,
            b"s" | b"S" if self.drafting() => Action::Save,
            b"n" | b"N" if !self.drafting() => Action::Rename,
            b"\x08" | b"\x7f" if !self.drafting() => Action::Delete,
            _ => match code {
                60 => Action::Rename,
                0x153 if !self.drafting() => Action::Delete,
                0x149 => Action::Page(false),
                0x151 => Action::Page(true),
                _ => Action::None,
            },
        }
    }
}

pub struct Layout {
    pub body: Rect,
    pub sidebar: Rect,
    pub search: Rect,
    pub record: Rect,
    pub confirm: Rect,
    pub dismiss: Rect,
    pub detail: Rect,
}
impl Layout {
    pub fn new(r: Rect) -> Self {
        let sidebar = Rect {
            x: r.x + 1,
            y: r.y + 40,
            w: (r.w / 3).clamp(210, 320),
            h: r.h - 41,
        };
        let detail = Rect {
            x: sidebar.x + sidebar.w + 1,
            y: sidebar.y,
            w: r.w - sidebar.w - 3,
            h: sidebar.h,
        };
        Self {
            body: Rect {
                x: r.x + 1,
                y: r.y + 40,
                w: r.w - 2,
                h: r.h - 41,
            },
            sidebar,
            detail,
            search: Rect {
                x: detail.x + 20,
                y: detail.y + 16,
                w: detail.w - 40,
                h: 34,
            },
            record: Rect {
                x: sidebar.x + sidebar.w / 2 - 22,
                y: r.y + r.h - 66,
                w: 44,
                h: 44,
            },
            confirm: Rect {
                x: detail.x + 20,
                y: detail.y + 148,
                w: 110,
                h: 32,
            },
            dismiss: Rect {
                x: detail.x + 140,
                y: detail.y + 148,
                w: 90,
                h: 32,
            },
        }
    }
    pub fn control(&self, i: usize) -> Rect {
        let gap = 8;
        let w = (self.detail.w - 48 - gap * 2) / 3;
        Rect {
            x: self.detail.x + 24 + i as i32 * (w + gap),
            y: self.detail.y + self.detail.h - 144,
            w,
            h: 34,
        }
    }
    pub fn item(&self, row: usize) -> Rect {
        Rect {
            x: self.sidebar.x + 8,
            y: self.sidebar.y + 58 + row as i32 * 58,
            w: self.sidebar.w - 16,
            h: 54,
        }
    }
    pub fn page(&self, down: bool) -> Rect {
        Rect {
            x: self.sidebar.x + if down { self.sidebar.w - 60 } else { 12 },
            y: self.sidebar.y + self.sidebar.h - 112,
            w: 48,
            h: 24,
        }
    }
}
pub trait Paint {
    fn fill(&mut self, r: Rect, color: u32);
    fn rounded(&mut self, r: Rect, radius: i32, color: u32);
    fn text(&mut self, x: i32, y: i32, text: &str, color: u32);
}
fn fit(text: &str, width: i32) -> usize {
    let mut used = 0;
    text.bytes()
        .take_while(|b| {
            used += crate::ui::ui_advance(*b);
            used <= width
        })
        .count()
}
fn label(p: &mut impl Paint, x: i32, y: i32, text: &str, width: i32, color: u32) {
    p.text(x, y, &text[..fit(text, width)], color);
}
fn wrapped(p: &mut impl Paint, r: Rect, text: &str, color: u32) {
    let mut rest = text;
    for row in 0..(r.h / 20) {
        if rest.is_empty() {
            break;
        }
        let end = fit(rest, r.w);
        if end == 0 {
            break;
        }
        let split = if end < rest.len() {
            rest[..end].rfind(' ').filter(|i| *i != 0).unwrap_or(end)
        } else {
            end
        };
        p.text(r.x, r.y + row * 20, &rest[..split], color);
        rest = rest[split..].trim_start();
    }
}
pub fn draw(p: &mut impl Paint, m: &Model, r: Rect) {
    let l = Layout::new(r);
    let fg = 0xe7e7e7;
    let dim = 0x999999;
    let red = 0xff4048;
    p.fill(l.body, 0x1e1e1e);
    p.fill(
        Rect {
            x: l.detail.x - 1,
            w: 1,
            ..l.detail
        },
        0x101010,
    );
    p.text(l.sidebar.x + 20, l.sidebar.y + 19, "All Recordings", fg);
    p.rounded(l.search, 17, 0x353535);
    label(
        p,
        l.search.x + 14,
        l.search.y + 7,
        if m.query.as_str().is_empty() {
            "Search titles"
        } else {
            m.query.as_str()
        },
        l.search.w - 28,
        if m.edit == Edit::Search { fg } else { dim },
    );
    for (row, index) in m
        .matching()
        .skip(m.offset)
        .take(Model::visible_rows(r))
        .enumerate()
    {
        let item = l.item(row);
        if m.selected == Some(index) {
            p.rounded(item, 7, 0x393939);
        }
        label(
            p,
            item.x + 12,
            item.y + 5,
            m.notes[index].title.as_str(),
            item.w - 24,
            fg,
        );
        p.text(
            item.x + 12,
            item.y + 31,
            time(m.notes[index].frames).as_str(),
            dim,
        );
    }
    if m.count == 0 {
        let x = l.sidebar.x + l.sidebar.w / 2;
        let y = l.sidebar.y + l.sidebar.h / 2 - 24;
        p.rounded(
            Rect {
                x: x - 25,
                y: y - 28,
                w: 50,
                h: 36,
            },
            5,
            0x555555,
        );
        p.fill(
            Rect {
                x: x - 21,
                y: y - 23,
                w: 42,
                h: 27,
            },
            0x1e1e1e,
        );
        p.fill(
            Rect {
                x: x - 20,
                y: y - 33,
                w: 18,
                h: 6,
            },
            0x555555,
        );
        let empty = if m.drafting() {
            ["Unsaved Recording", "Use Save to keep this memo"]
        } else {
            ["No Recordings", "Click Record to start"]
        };
        for (dy, text, color) in [(28, empty[0], fg), (54, empty[1], dim)] {
            let width: i32 = text.bytes().map(crate::ui::ui_advance).sum();
            p.text(x - width / 2, y + dy, text, color);
        }
    } else if m.matching().next().is_none() {
        p.text(
            l.sidebar.x + 22,
            l.sidebar.y + 100,
            "No matching titles",
            dim,
        );
    }
    if m.matching().count() > Model::visible_rows(r) {
        for (down, label) in [(false, "Prev"), (true, "Next")] {
            let b = l.page(down);
            p.text(b.x + 4, b.y + 5, label, dim);
        }
    }
    p.rounded(l.record, 22, if m.drafting() { 0x653034 } else { red });
    if m.modal() {
        let title = match m.edit {
            Edit::Rename => "Rename recording",
            Edit::Delete => "Delete recording permanently?",
            _ => "Discard unsaved recording?",
        };
        label(
            p,
            l.detail.x + 20,
            l.detail.y + 78,
            title,
            l.detail.w - 40,
            fg,
        );
        label(
            p,
            l.detail.x + 20,
            l.detail.y + 110,
            if m.edit == Edit::Rename {
                m.entry.as_str()
            } else {
                "This cannot be undone."
            },
            l.detail.w - 40,
            dim,
        );
        for (b, label) in [(l.confirm, "Confirm"), (l.dismiss, "Cancel")] {
            p.rounded(b, 7, 0x454545);
            p.text(b.x + 12, b.y + 6, label, fg);
        }
        wrapped(
            p,
            Rect {
                x: l.detail.x + 20,
                y: l.detail.y + 200,
                w: l.detail.w - 40,
                h: 80,
            },
            m.status.as_str(),
            dim,
        );
        return;
    }
    if m.drafting() || m.selected.is_some() {
        let x = l.detail.x + 24;
        let title = if m.drafting() {
            "New Recording"
        } else {
            m.selected.map(|i| m.notes[i].title.as_str()).unwrap_or("")
        };
        label(p, x, l.detail.y + 84, title, l.detail.w - 48, fg);
        let frames = if m.drafting() {
            m.frames
        } else {
            m.selected.map_or(0, |i| m.notes[i].frames)
        };
        p.text(
            x,
            l.detail.y + 119,
            time(if matches!(m.mode, Mode::Playing | Mode::PlaybackPaused) {
                m.position
            } else {
                frames
            })
            .as_str(),
            fg,
        );
        label(
            p,
            x,
            l.detail.y + 148,
            "WAV / 48 kHz / stereo PCM16",
            l.detail.w - 48,
            dim,
        );
        let wave_y = l.detail.y + (l.detail.h - 144) / 2 + 34;
        let wave_w = l.detail.w - 48;
        p.fill(
            Rect {
                x,
                y: wave_y,
                w: wave_w,
                h: 1,
            },
            0x4a3030,
        );
        for i in 0..m.wave.len() {
            let h = (i32::from(m.wave.at(i)) * 56 / 32768).max(1);
            let bx = x + i as i32 * wave_w / m.wave.len().max(1) as i32;
            p.fill(
                Rect {
                    x: bx,
                    y: wave_y - h,
                    w: 2,
                    h: h * 2,
                },
                red,
            );
        }
        if matches!(m.mode, Mode::Playing | Mode::PlaybackPaused) && frames != 0 {
            p.fill(
                Rect {
                    x: x + (m.position.min(frames) * wave_w as u64 / frames) as i32,
                    y: wave_y - 60,
                    w: 1,
                    h: 120,
                },
                fg,
            );
        }
        let labels = if m.drafting() {
            [
                if m.mode == Mode::Recording {
                    "Pause"
                } else {
                    "Resume"
                },
                "Save",
                "Cancel",
            ]
        } else {
            [
                if m.mode == Mode::Playing {
                    "Pause"
                } else {
                    "Play"
                },
                "Rename",
                "Delete",
            ]
        };
        for (i, label) in labels.into_iter().enumerate() {
            let b = l.control(i);
            p.rounded(b, 7, 0x343434);
            p.text(b.x + 8, b.y + 7, label, fg);
        }
    }
    let mut info = Text::<96>::default();
    let state = match m.mode {
        Mode::Recording => "MIC ON",
        Mode::Paused => "Mic paused",
        Mode::Playing => "Playing",
        Mode::PlaybackPaused => "Playback paused",
        _ => "Microphone off",
    };
    write!(
        info,
        "{} | max {} | level {}%",
        state,
        time(m.limit).as_str(),
        u32::from(m.level) * 100 / 32768
    )
    .unwrap();
    label(
        p,
        l.detail.x + 20,
        l.detail.y + l.detail.h - 98,
        info.as_str(),
        l.detail.w - 40,
        if m.mode == Mode::Recording { red } else { dim },
    );
    wrapped(
        p,
        Rect {
            x: l.detail.x + 20,
            y: l.detail.y + l.detail.h - 72,
            w: l.detail.w - 40,
            h: 60,
        },
        m.status.as_str(),
        dim,
    );
}

#[cfg(test)]
mod host;
#[cfg(any(test, target_os = "none"))]
pub mod native;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wav_is_standard_and_rejects_truncation_or_wrong_format() {
        let h = wav_header(48_000).unwrap();
        assert_eq!(wav_frames(&h, 192_044), Some(48_000));
        assert_eq!(wav_frames(&h, 192_043), None);
        for i in [0, 4, 8, 16, 20, 22, 24, 28, 32, 34, 36, 40] {
            let mut bad = h;
            bad[i] ^= 1;
            assert_eq!(wav_frames(&bad, 192_044), None, "byte {i}");
        }
        assert_eq!(wav_frames(&wav_header(0).unwrap(), 44), None);
        assert!(wav_header(u64::MAX).is_none());
        assert_eq!(frame_limit(2 * 1024 * 1024), 524_277);
        assert_eq!(frame_limit(43), 0);
        assert_eq!(frame_limit(usize::MAX), MAX_FRAMES);
    }
    #[test]
    fn real_pcm_waveform_preserves_peaks_and_does_not_invent_silence() {
        let mut w = Waveform::default();
        assert!(w.is_empty());
        w.push(&[0, 0, i16::MIN, 24]);
        assert_eq!(w.at(0), 32768);
        let quiet_fixture = [0i16; 960];
        for _ in 0..320 {
            w.push(&quiet_fixture);
        }
        assert!(w.len() <= BINS);
        assert_eq!(w.at(0), 32768);
        assert_eq!(w.at(w.len() - 1), 0);
    }
    #[test]
    fn title_paths_search_and_actual_clicks() {
        assert!(title_valid("Meeting 2"));
        for title in ["", "../oops", " title", "title ", ".", "..", "a\\b", "a:b"] {
            assert!(!title_valid(title));
            assert!(path(title).is_err());
        }
        let mut m = Model::default();
        m.count = 2;
        m.notes[0].title.set("Meeting").unwrap();
        m.notes[1].title.set("Idea").unwrap();
        m.query.set("eEt").unwrap();
        assert_eq!(m.matching().collect::<std::vec::Vec<_>>(), [0]);
        m.query.set("transcript").unwrap();
        assert_eq!(m.matching().count(), 0);
        m.query.set("").unwrap();
        let r = Rect {
            x: 0,
            y: 0,
            w: 900,
            h: 560,
        };
        let l = Layout::new(r);
        let b = l.item(1);
        assert_eq!(m.click(r, b.x + 2, b.y + 2), Action::Select(1));
        m.mode = Mode::Recording;
        assert_eq!(m.click(r, b.x + 2, b.y + 2), Action::None);
        assert_eq!(m.key(0, b" "), Action::Pause);
        m.edit = Edit::Delete;
        assert_eq!(m.click(r, l.record.x + 2, l.record.y + 2), Action::None);
        assert_eq!(m.key(0, b"r"), Action::None);
        assert_eq!(m.key(0, b"\r"), Action::Confirm);
    }
    extern crate std;
}
