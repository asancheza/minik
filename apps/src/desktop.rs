//! Bounded shared desktop input and persisted preference model.
use core::fmt::{self, Write};

#[derive(Clone)]
pub struct Text<const N: usize> {
    bytes: [u8; N],
    len: usize,
}
impl<const N: usize> Default for Text<N> {
    fn default() -> Self {
        Self {
            bytes: [0; N],
            len: 0,
        }
    }
}
impl<const N: usize> Text<N> {
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).expect("ASCII desktop input")
    }
    pub fn set(&mut self, value: &str) -> Result<(), fmt::Error> {
        if !value.is_ascii() || value.len() > N {
            return Err(fmt::Error);
        }
        self.len = 0;
        self.write_str(value)
    }
    pub fn push(&mut self, byte: u8) -> bool {
        if (32..127).contains(&byte) && self.len < N {
            self.bytes[self.len] = byte;
            self.len += 1;
            return true;
        }
        false
    }
    pub fn pop(&mut self) {
        self.len = self.len.saturating_sub(1);
    }
}
impl<const N: usize> fmt::Write for Text<N> {
    fn write_str(&mut self, value: &str) -> fmt::Result {
        if !value.is_ascii() || self.len + value.len() > N {
            return Err(fmt::Error);
        }
        self.bytes[self.len..self.len + value.len()].copy_from_slice(value.as_bytes());
        self.len += value.len();
        Ok(())
    }
}

pub fn child_path(parent: &str, name: &str) -> Result<Text<127>, fmt::Error> {
    if !valid_path(parent)
        || name.is_empty()
        || name == "."
        || name == ".."
        || name.bytes().any(|b| !b.is_ascii_graphic() || b == b'/')
    {
        return Err(fmt::Error);
    }
    let mut path = Text::default();
    use fmt::Write;
    write!(
        path,
        "{}{}{}",
        parent,
        if parent == "/" { "" } else { "/" },
        name
    )?;
    Ok(path)
}
pub fn pdf_path(path: &str) -> bool {
    valid_path(path)
        && path.as_bytes()[path.len().saturating_sub(4)..].eq_ignore_ascii_case(b".pdf")
}

pub fn preview_command(path: &str) -> Result<Text<144>, fmt::Error> {
    if !pdf_path(path) {
        return Err(fmt::Error);
    }
    let mut command = Text::default();
    write!(command, "/data/preview {}", path)?;
    Ok(command)
}

pub fn valid_path(path: &str) -> bool {
    path == "/"
        || (path.starts_with('/')
            && path.len() < 128
            && path.bytes().all(|b| b.is_ascii_graphic())
            && (path == "/" || !path.ends_with('/'))
            && !path
                .split('/')
                .skip(1)
                .any(|part| part.is_empty() || part == "." || part == ".."))
}
pub fn parent_path(path: &str) -> &str {
    match path.rfind('/') {
        Some(0) | None => "/",
        Some(at) => &path[..at],
    }
}

pub const TRASH_ROOT: &str = "/data/.minik-trash";
pub const TRASH_FILES: &str = "/data/.minik-trash/files";
pub const TRASH_INFO: &str = "/data/.minik-trash/info";

pub struct TrashRecord {
    pub original: Text<127>,
    pub node: u64,
}
impl TrashRecord {
    pub fn original_allowed(path: &str) -> bool {
        valid_path(path)
            && path != "/"
            && path != "/data"
            && path != TRASH_ROOT
            && !path.starts_with("/data/.minik-trash/")
    }
    pub fn parse(value: &str) -> Option<Self> {
        let mut lines = value.split(' ');
        if lines.next()? != "MTR1" {
            return None;
        }
        let node = lines.next()?.parse::<u64>().ok()?;
        let path = lines.next()?;
        if node == 0 || !Self::original_allowed(path) || lines.next().is_some() {
            return None;
        }
        let mut original = Text::default();
        original.set(path).ok()?;
        Some(Self { original, node })
    }
    pub fn encode(&self) -> Result<Text<160>, fmt::Error> {
        if self.node == 0 || !Self::original_allowed(self.original.as_str()) {
            return Err(fmt::Error);
        }
        let mut value = Text::default();
        write!(value, "MTR1 {} {}", self.node, self.original.as_str())?;
        Ok(value)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Focus {
    #[default]
    Off,
    Manual,
    Until(u64),
}
impl Focus {
    pub fn hour(now_ms: u64) -> Option<Self> {
        now_ms.checked_add(3_600_000).map(Self::Until)
    }

    pub fn expired(self, now_ms: u64) -> bool {
        matches!(self, Self::Until(deadline) if now_ms >= deadline)
    }

    pub fn allows_alerts(self) -> bool {
        self == Self::Off
    }
}

#[derive(Default)]
pub struct Attention {
    pub focus: Focus,
    pub quiet: u64,
    watermark: u64,
    visible_until: u64,
    pub summary: bool,
}
impl Attention {
    pub fn source(&mut self, total: u64) {
        self.watermark = total;
    }

    pub fn select(&mut self, focus: Focus, now: u64) {
        let previous = self.focus;
        if self.focus == Focus::Off && focus != Focus::Off {
            self.quiet = 0;
            self.visible_until = 0;
        }
        self.focus = focus;
        if focus == Focus::Off && previous != Focus::Off && self.quiet != 0 {
            self.summary = true;
            self.visible_until = now.saturating_add(3000);
        }
    }

    pub fn observe(&mut self, total: u64, now: u64) -> bool {
        let changed = self.tick(now);
        let count = total.saturating_sub(self.watermark);
        self.watermark = total;
        if count == 0 {
            return changed;
        }
        if self.focus.allows_alerts() {
            self.summary = false;
            self.visible_until = now.saturating_add(3000);
        } else {
            self.quiet = self.quiet.saturating_add(count);
        }
        true
    }

    pub fn tick(&mut self, now: u64) -> bool {
        if self.focus.expired(now) {
            self.select(Focus::Off, now);
            return true;
        }
        if self.visible_until != 0 && now >= self.visible_until {
            self.visible_until = 0;
            return true;
        }
        false
    }

    pub fn visible(&self, now: u64) -> bool {
        self.focus == Focus::Off && now < self.visible_until
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CalendarDate {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub weekday: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}
impl CalendarDate {
    pub fn from_unix(seconds: u64) -> Option<Self> {
        if !(946_684_800..4_102_444_800).contains(&seconds) {
            return None;
        }
        let days = (seconds - 946_684_800) / 86400;
        let weekday = ((days + 6) % 7) as u8;
        let mut remaining = days;
        let mut year = 2000;
        loop {
            let length = if leap(year) { 366 } else { 365 };
            if remaining < length {
                break;
            }
            remaining -= length;
            year += 1;
        }
        let mut month = 1;
        while remaining >= u64::from(month_days(year, month)) {
            remaining -= u64::from(month_days(year, month));
            month += 1;
        }
        Some(Self {
            year,
            month,
            day: remaining as u8 + 1,
            weekday,
            hour: (seconds % 86400 / 3600) as u8,
            minute: (seconds % 3600 / 60) as u8,
            second: (seconds % 60) as u8,
        })
    }
    pub fn month_days(self) -> u8 {
        month_days(self.year, self.month)
    }
    pub fn first_weekday(self) -> u8 {
        (self.weekday + 7 - (self.day - 1) % 7) % 7
    }
}
fn leap(year: u16) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}
fn month_days(year: u16, month: u8) -> u8 {
    match month {
        2 if leap(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        _ => panic!("invalid calendar month"),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Preferences {
    pub light: bool,
    pub accent: u8,
    pub footer: bool,
    pub backgrounds: [u8; 4],
    pub motion: bool,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            light: false,
            accent: 0,
            footer: true,
            backgrounds: [0; 4],
            motion: false,
        }
    }
}
impl Preferences {
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let version = match bytes.get(..4)? {
            b"MDP1" => 1,
            b"MDP2" => 2,
            b"MDP3" => 3,
            b"MDP4" => 4,
            _ => return None,
        };
        let length = match version {
            4 => 12,
            3 => 9,
            _ => 8,
        };
        if bytes.len() != length
            || bytes[4] > 1
            || bytes[5] > 2
            || bytes[6]
                > match version {
                    1 => 1,
                    2 => 5,
                    _ => 17,
                }
            || (version >= 3 && bytes[7] > 1)
            || (version == 4 && bytes[8..11].iter().any(|choice| *choice > 8))
            || *bytes.last()? != b'\n'
        {
            return None;
        }
        Some(Self {
            light: bytes[4] != 0,
            accent: bytes[5],
            footer: bytes[6] & 1 != 0,
            backgrounds: if version == 4 {
                [bytes[6] >> 1, bytes[8], bytes[9], bytes[10]]
            } else {
                [bytes[6] >> 1; 4]
            },
            motion: version >= 3 && bytes[7] != 0,
        })
    }
    pub fn encode(self) -> [u8; 12] {
        [
            b'M',
            b'D',
            b'P',
            b'4',
            u8::from(self.light),
            self.accent,
            u8::from(self.footer) | self.backgrounds[0] << 1,
            u8::from(self.motion),
            self.backgrounds[1],
            self.backgrounds[2],
            self.backgrounds[3],
            b'\n',
        ]
    }
    pub fn accent_color(self) -> u32 {
        [0x1958b7, 0x693db5, 0x14796f][self.accent as usize]
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    #[test]
    fn legacy_preferences_keep_every_original_field_and_disable_photo_motion() {
        for light in 0..=1 {
            for accent in 0..=2 {
                for footer in 0..=1 {
                    for background in 0..=2 {
                        let mdp2 = [
                            b'M', b'D', b'P', b'2', light, accent,
                            footer | background << 1, b'\n',
                        ];
                        let value = Preferences::decode(&mdp2).unwrap();
                        assert_eq!(
                            value,
                            Preferences {
                                light: light != 0,
                                accent,
                                footer: footer != 0,
                                backgrounds: [background; 4],
                                motion: false,
                            }
                        );
                        assert_eq!(Preferences::decode(&value.encode()), Some(value));
                    }
                    let mdp1 = [b'M', b'D', b'P', b'1', light, accent, footer, b'\n'];
                    let value = Preferences::decode(&mdp1).unwrap();
                    assert_eq!(value.backgrounds, [0; 4]);
                    assert!(!value.motion);
                    assert_eq!(value.light, light != 0);
                    assert_eq!(value.accent, accent);
                    assert_eq!(value.footer, footer != 0);
                }
            }
        }
    }
    #[test]
    fn focus_expiry_is_monotonic_bounded_and_independent_of_media() {
        let start = 80_123;
        let hour = Focus::hour(start).unwrap();
        assert!(!hour.expired(start - 1));
        assert!(!hour.expired(start + 3_599_999));
        assert!(hour.expired(start + 3_600_000));
        assert!(hour.expired(start + 3_600_001));
        assert!(!hour.allows_alerts());
        assert!(Focus::Off.allows_alerts());
        assert!(!Focus::Manual.allows_alerts());
        assert!(!Focus::Manual.expired(u64::MAX));
        assert_eq!(Focus::hour(u64::MAX), None);
    }

    #[test]
    fn terminal_attention_coalesces_without_replaying_or_losing_quiet_counts() {
        let mut a = Attention::default();
        a.source(8);
        assert!(!a.observe(8, 100));
        assert!(a.observe(10, 100));
        assert!(a.visible(3099));
        assert!(!a.visible(3100));
        a.select(Focus::hour(200).unwrap(), 200);
        assert!(!a.visible(201));
        assert!(a.observe(12, 201));
        assert_eq!(a.quiet, 2);
        assert!(!a.tick(3_600_199));
        assert!(a.tick(3_600_200));
        assert_eq!(a.focus, Focus::Off);
        assert!(a.summary && a.visible(3_600_201));
        assert!(a.observe(13, 3_600_201));
        assert!(!a.summary);
        a.source(0);
        assert!(!a.observe(0, 3_600_202));
        assert!(a.observe(1, 3_600_203));
        a.select(Focus::hour(4_000_000).unwrap(), 4_000_000);
        assert!(a.observe(2, 4_000_001));
        assert_eq!(a.quiet, 1);
        assert!(a.observe(3, 7_600_000));
        assert_eq!(a.focus, Focus::Off);
        assert_eq!(a.quiet, 1, "an event at expiry must not be quieted");
        a.select(Focus::Off, 7_600_500);
        assert!(!a.visible(7_603_000), "Off must not restart an old summary");
    }

    #[test]
    fn preview_dispatch_is_one_bounded_absolute_pdf_argument() {
        assert_eq!(preview_command("/data/work/Report.PDF").unwrap().as_str(),
                   "/data/preview /data/work/Report.PDF");
        for path in ["report.pdf", "/data/a.pdf --proof", "/data/a.pdf\n",
                     "/data/../a.pdf", "/data//a.pdf", "/data/a.txt"] {
            assert!(preview_command(path).is_err(), "{path}");
        }
        let longest = std::format!("/{}.pdf", "x".repeat(122));
        assert_eq!(longest.len(), 127);
        assert!(preview_command(&longest).is_ok());
        assert!(preview_command(&std::format!("/{longest}")).is_err());
    }
    #[test]
    fn trash_record_roundtrip_preserves_identity_and_rejects_ambiguous_paths() {
        let record = TrashRecord::parse("MTR1 42 /data/work/note.txt").unwrap();
        assert_eq!(record.node, 42);
        assert_eq!(record.original.as_str(), "/data/work/note.txt");
        assert_eq!(
            record.encode().unwrap().as_str(),
            "MTR1 42 /data/work/note.txt"
        );
        for invalid in [
            "MTR1 42 /data/work/note.txt extra",
            "MTR1 42 /data/work/note.txt\n",
            "MTR1 0 /data/work/note.txt",
            "MTR1 42 /data/../protected",
            "MTR1 42 /data/.minik-trash/files/x",
            "MTR1 42 /data",
            "MTR1 42 /",
            "MTR2 42 /data/work/note.txt",
        ] {
            assert!(TrashRecord::parse(invalid).is_none(), "{invalid}");
        }
    }
    #[test]
    fn utc_calendar_handles_leap_midnight_weekday_and_rtc_bounds() {
        let first = CalendarDate::from_unix(946_684_800).unwrap();
        assert_eq!(
            (first.year, first.month, first.day, first.weekday),
            (2000, 1, 1, 6)
        );
        let leap_day = CalendarDate::from_unix(1_582_934_400).unwrap();
        assert_eq!((leap_day.year, leap_day.month, leap_day.day), (2020, 2, 29));
        assert_eq!((leap_day.month_days(), leap_day.first_weekday()), (29, 6));
        let march = CalendarDate::from_unix(1_583_020_800).unwrap();
        assert_eq!((march.month, march.day, march.weekday), (3, 1, 0));
        let last = CalendarDate::from_unix(4_102_444_799).unwrap();
        assert_eq!(
            (
                last.year,
                last.month,
                last.day,
                last.hour,
                last.minute,
                last.second
            ),
            (2099, 12, 31, 23, 59, 59)
        );
        assert!(CalendarDate::from_unix(946_684_799).is_none());
        assert!(CalendarDate::from_unix(4_102_444_800).is_none());
    }
    #[test]
    fn navigation_never_builds_ambiguous_or_overflowing_paths() {
        assert_eq!(child_path("/", "data").unwrap().as_str(), "/data");
        assert_eq!(
            child_path("/data", "note.txt").unwrap().as_str(),
            "/data/note.txt"
        );
        for name in ["..", ".", "a/b", "a\nb", ""] {
            assert!(child_path("/data", name).is_err());
        }
        for path in ["data", "/data/", "/data//x", "/data/../bin"] {
            assert!(!valid_path(path));
        }
        assert!(child_path(&std::format!("/{}", "a".repeat(120)), "toolong").is_err());
        assert_eq!(parent_path("/data/notes"), "/data");
        assert_eq!(parent_path("/data"), "/");
    }
    #[test]
    fn preferences_round_trip_and_reject_corruption() {
        let p = Preferences {
            light: true,
            accent: 2,
            footer: false,
            backgrounds: [2; 4],
            motion: false,
        };
        assert_eq!(Preferences::decode(&p.encode()), Some(p));
        for background in 0..9 {
            for motion in [false, true] {
                let value = Preferences {
                    backgrounds: [
                        background,
                        (background + 1) % 9,
                        (background + 2) % 9,
                        (background + 3) % 9,
                    ],
                    motion,
                    ..p
                };
                assert_eq!(Preferences::decode(&value.encode()), Some(value));
            }
        }
        for corrupt in [
            b"MDP3\x00\x00\x12\x00\n".as_slice(),
            b"MDP3\x00\x00\x00\x02\n",
            b"MDP3\x00\x00\x00\x00\nx",
            b"MDP4\x00\x00\x00\x00\x00\x00\n",
            b"MDP4\x00\x00\x00\x00\x09\x00\x00\n",
            b"MDP4\x00\x00\x00\x00\x00\x09\x00\n",
            b"MDP4\x00\x00\x00\x00\x00\x00\x09\n",
            b"MDP4\x00\x00\x12\x00\x00\x00\x00\n",
            b"MDP4\x00\x00\x00\x02\x00\x00\x00\n",
            b"MDP4\x00\x00\x00\x00\x00\x00\x00\nx",
        ] {
            assert!(Preferences::decode(corrupt).is_none());
        }
        assert_eq!(Preferences::decode(b"MDP1\x01\x03\x01\n"), None);
        assert_eq!(Preferences::decode(b"MDP1"), None);
        assert_eq!(Preferences::decode(b"MDP1\x01\x02\x01\nx"), None);
        assert_eq!(
            Preferences::decode(b"MDP1\x01\x02\x01\n")
                .unwrap()
                .backgrounds,
            [0; 4]
        );
        assert_eq!(Preferences::decode(b"MDP2\x01\x02\x06\n"), None);
        assert_eq!(Preferences::decode(b"MDP1\x01\x02\x02\n"), None);
        for background in 0..3 {
            for footer in [false, true] {
                let value = Preferences {
                    backgrounds: [background; 4],
                    footer,
                    ..p
                };
                assert_eq!(Preferences::decode(&value.encode()), Some(value));
            }
        }

    }

    #[test]
    fn photograph_preferences_migrate_and_preserve_independent_workspace_choices() {
        for background in 0..9 {
            for motion in 0..=1 {
                let old = [b'M', b'D', b'P', b'3', 1, 2, 1 | background << 1, motion, b'\n'];
                let mut value = Preferences::decode(&old).unwrap();
                assert_eq!(value.backgrounds, [background; 4]);
                assert_eq!(value.motion, motion != 0);
                for workspace in 0..4 {
                    let previous = value;
                    value.backgrounds[workspace] = (background + workspace as u8 + 1) % 9;
                    let reopened = Preferences::decode(&value.encode()).unwrap();
                    assert_eq!(reopened, value);
                    for other in 0..4 {
                        if other != workspace {
                            assert_eq!(reopened.backgrounds[other], previous.backgrounds[other]);
                        }
                    }
                    assert_eq!(reopened.light, previous.light);
                    assert_eq!(reopened.accent, previous.accent);
                    assert_eq!(reopened.footer, previous.footer);
                    assert_eq!(reopened.motion, previous.motion);
                }
            }
        }
    }
}
