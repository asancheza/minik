use super::{Rect, Row};
use core::cell::{Cell, RefCell};
use core::fmt::Write;
use minik_apps::{
    desktop::Text,
    media::{Error, State},
    music::{Library, Player, LIBRARY_ROWS, TRACKS},
    ui,
};
use minik_user as os;

#[derive(Clone, Copy)]
pub struct Playback {
    pub title: &'static str,
    pub status: &'static str,
    pub playing: bool,
    pub volume: u16,
    pub muted: bool,
}

pub struct Music {
    profile: bool,
    player: RefCell<Option<Player>>,
    selected: Cell<usize>,
    volume: Cell<u16>,
    muted: Cell<bool>,
    repeating: Cell<bool>,
    stopped: Cell<bool>,
    status: RefCell<Text<144>>,
    dirty: Cell<bool>,
    last_service: Cell<u64>,
    last_second: Cell<u64>,
    library: RefCell<Library>,
    sources: Cell<bool>,
    source_selection: Cell<usize>,
    searching: Cell<bool>,
}
impl Music {
    pub fn playback(&self) -> Playback {
        let state = self.player.borrow().as_ref().map(Player::state);
        Playback {
            title: TRACKS[self.selected.get()].title,
            status: match state {
                Some(State::Playing) => "Playing / native AC97",
                Some(State::Paused) if self.stopped.get() => "Stopped / native AC97",
                Some(State::Paused) => "Paused / native AC97",
                Some(State::Ended) => "Playback ended",
                Some(State::Error) => "Playback error; open Music",
                None => "Not loaded; open Music to play",
            },
            playing: state == Some(State::Playing),
            volume: self.volume.get(),
            muted: self.muted.get(),
        }
    }
    pub fn set_volume(&self, value: u16) {
        self.volume(value.min(1000), self.muted.get());
    }
    pub fn new(profile: bool) -> Self {
        let mut status = Text::default();
        status
            .set("Complete CC0 recordings on this device. Search or select, then Play.")
            .expect("bounded");
        Self {
            profile,
            player: RefCell::new(None),
            selected: Cell::new(0),
            volume: Cell::new(1000),
            muted: Cell::new(false),
            repeating: Cell::new(false),
            stopped: Cell::new(true),
            status: RefCell::new(status),
            dirty: Cell::new(true),
            last_service: Cell::new(0),
            last_second: Cell::new(0),
            library: RefCell::new(Library::default()),
            sources: Cell::new(false),
            source_selection: Cell::new(0),
            searching: Cell::new(false),
        }
    }
    fn ensure(&self) -> Result<(), Error> {
        if !self.profile {
            return Err(Error::System(os::NO_MEMORY));
        }
        let empty = self.player.borrow().is_none();
        if empty {
            if let Err(error) = super::report_memory("music-load-before") {
                os::eprintln!("Music memory accounting failed ({})", error);
            }
            let mut player = Player::open(self.selected.get())?;
            player.set_volume(self.volume.get(), self.muted.get())?;
            player.set_repeat(self.repeating.get());
            *self.player.borrow_mut() = Some(player);
            if let Err(error) = super::report_memory("music-load-after") {
                os::eprintln!("Music memory accounting failed ({})", error);
            }
        }
        Ok(())
    }
    fn fail(&self, error: Error) {
        if let Err(error) = super::report_memory("music-load-error") {
            os::eprintln!("Music memory accounting failed ({})", error);
        }
        let mut status = self.status.borrow_mut();
        status.set("").expect("empty");
        match error {
            Error::System(code) => write!(
                status,
                "Music: {} ({}). Check audio, track files and --desktop-profile.",
                os::error_message(code),
                code
            ),
            other => write!(
                status,
                "Music: {:?}. The track could not be played; select or retry.",
                other
            ),
        }
        .expect("bounded error");
        os::eprintln!("{}", status.as_str());
        self.dirty.set(true);
    }
    fn action(&self, action: impl FnOnce(&mut Player) -> Result<(), Error>) {
        let result = self.ensure().and_then(|_| {
            let mut player = self.player.borrow_mut();
            let player = player.as_mut().expect("loaded");
            action(player)?;
            self.selected.set(player.index());
            Ok(())
        });
        match result {
            Ok(()) => {
                self.status
                    .borrow_mut()
                    .set("Local CC0-1.0 recording / native MP2 / AC97 playback")
                    .expect("bounded");
            }
            Err(error) => self.fail(error),
        }
        self.dirty.set(true);
        self.trace();
    }
    fn select(&self, index: usize) {
        if index >= TRACKS.len() {
            return;
        }
        self.selected.set(index);
        self.library.borrow_mut().reveal(index);
        self.stopped.set(false);
        self.action(|player| {
            if player.index() != index || player.state() == State::Error {
                player.select(index)
            } else {
                Ok(())
            }
        });
    }
    fn play_pause(&self) {
        self.stopped.set(false);
        self.action(|player| {
            if player.state() == State::Playing {
                player.pause()
            } else {
                player.play()
            }
        });
    }
    fn stop(&self) {
        self.action(|player| {
            player.stop()?;
            self.stopped.set(true);
            Ok(())
        });
    }
    fn volume(&self, value: u16, muted: bool) {
        self.action(|player| {
            player.set_volume(value, muted)?;
            self.volume.set(value);
            self.muted.set(muted);
            Ok(())
        });
    }
    pub fn key(&self, key: u16, bytes: &[u8]) {
        if key & 128 != 0 && key < 256 {
            return;
        }
        if self.searching.get() {
            if bytes == b"\r" {
                self.searching.set(false);
            } else if key == 14 || bytes == b"\x08" {
                self.library.borrow_mut().backspace();
            } else {
                for byte in bytes
                    .iter()
                    .copied()
                    .filter(|byte| (32..127).contains(byte))
                {
                    if !self.library.borrow_mut().push(byte) {
                        self.status
                            .borrow_mut()
                            .set("Search is limited to 48 ASCII characters.")
                            .expect("bounded");
                        break;
                    }
                }
            }
            self.dirty.set(true);
            self.trace();
            return;
        }
        if bytes == b"/" {
            self.searching.set(true);
            self.dirty.set(true);
            self.trace();
            return;
        }
        if matches!(key, 0x149 | 0x151) {
            self.library.borrow_mut().scroll(key == 0x151);
            self.dirty.set(true);
            self.trace();
            return;
        }
        if matches!(key, 0x148 | 0x150) {
            let current = if self.sources.get() {
                self.source_selection.get()
            } else {
                self.selected.get()
            };
            let next = self.library.borrow_mut().adjacent(current, key == 0x150);
            if let Some(index) = next {
                if self.sources.get() {
                    self.source_selection.set(index);
                } else {
                    self.select(index);
                }
            }
            self.dirty.set(true);
            self.trace();
            return;
        }
        if self.sources.get() {
            return;
        }
        match key {
            0x14b | 0x14d => {
                let position = self.player.borrow().as_ref().map(|player| {
                    if key == 0x14b {
                        player.position_ms().saturating_sub(5000)
                    } else {
                        (player.position_ms() + 5000).min(player.duration_ms())
                    }
                });
                if let Some(position) = position {
                    self.seek(position);
                }
            }
            _ => match bytes {
                b" " | b"\r" => self.play_pause(),
                b"s" | b"S" => self.stop(),
                b"n" | b"N" => {
                    self.stopped.set(false);
                    self.action(Player::next);
                }
                b"b" | b"B" => {
                    self.stopped.set(false);
                    self.action(Player::previous);
                }
                b"m" | b"M" => self.volume(self.volume.get(), !self.muted.get()),
                b"+" | b"=" => self.volume(
                    self.volume.get().saturating_add(100).min(1000),
                    self.muted.get(),
                ),
                b"-" => self.volume(self.volume.get().saturating_sub(100), self.muted.get()),
                b"r" | b"R" => {
                    let repeat = !self.repeating.get();
                    self.action(|player| {
                        player.set_repeat(repeat);
                        self.repeating.set(repeat);
                        Ok(())
                    });
                }
                _ => {}
            },
        }
    }
    fn seek(&self, position: u64) {
        self.stopped.set(false);
        self.action(|player| player.seek_ms(position));
    }
    pub fn progress(r: Rect) -> Rect {
        Rect {
            x: r.x + 266,
            y: r.y + r.h - 150,
            w: r.w - 290,
            h: 18,
        }
    }
    fn button(r: Rect, index: i32) -> Rect {
        Rect {
            x: r.x + 266 + index * 70,
            y: r.y + r.h - 112,
            w: 62,
            h: 34,
        }
    }
    pub fn click(&self, x: i32, y: i32, r: Rect) {
        for index in 0..2 {
            if (Rect {
                x: r.x + 12 + index * 112,
                y: r.y + 58,
                w: 108,
                h: 28,
            })
            .contains(x, y)
            {
                self.sources.set(index == 1);
                self.searching.set(false);
                self.source_selection.set(self.selected.get());
                self.dirty.set(true);
                self.trace();
                return;
            }
        }
        if (Rect {
            x: r.x + 12,
            y: r.y + 108,
            w: 220,
            h: 28,
        })
        .contains(x, y)
        {
            self.searching.set(true);
            self.dirty.set(true);
            return;
        }
        self.searching.set(false);
        for row in 0..LIBRARY_ROWS {
            if (Rect {
                x: r.x + 12,
                y: r.y + 144 + row as i32 * 48,
                w: 220,
                h: 44,
            })
            .contains(x, y)
            {
                let index = self.library.borrow().row(row);
                if let Some(index) = index {
                    if self.sources.get() {
                        self.source_selection.set(index);
                    } else {
                        self.select(index);
                    }
                }
                self.dirty.set(true);
                self.trace();
                return;
            }
        }
        for down in [false, true] {
            if (Rect {
                x: r.x + 12 + if down { 112 } else { 0 },
                y: r.y + r.h - 102,
                w: 108,
                h: 28,
            })
            .contains(x, y)
            {
                self.library.borrow_mut().scroll(down);
                self.dirty.set(true);
                self.trace();
                return;
            }
        }
        if self.sources.get() {
            return;
        }
        let progress = Self::progress(r);
        if progress.contains(x, y) {
            let duration = self.player.borrow().as_ref().map_or(0, Player::duration_ms);
            if duration != 0 {
                self.seek(duration * (x - progress.x) as u64 / progress.w.max(1) as u64);
            }
            return;
        }
        for index in 0..5 {
            if Self::button(r, index).contains(x, y) {
                match index {
                    0 => {
                        self.stopped.set(false);
                        self.action(Player::previous);
                    }
                    1 => self.play_pause(),
                    2 => {
                        self.stopped.set(false);
                        self.action(Player::next);
                    }
                    3 => self.stop(),
                    _ => {
                        let repeat = !self.repeating.get();
                        self.action(|player| {
                            player.set_repeat(repeat);
                            self.repeating.set(repeat);
                            Ok(())
                        });
                    }
                }
                return;
            }
        }
        let volume = Rect {
            x: r.x + 266,
            y: r.y + r.h - 60,
            w: 220,
            h: 18,
        };
        if volume.contains(x, y) {
            self.volume(((x - volume.x) * 1000 / volume.w) as u16, self.muted.get());
        } else if (Rect {
            x: volume.x + 240,
            y: volume.y - 4,
            w: 70,
            h: 26,
        })
        .contains(x, y)
        {
            self.volume(self.volume.get(), !self.muted.get());
        }
    }
    // The renderer services this same owner between scanlines; no second decoder or audio lease.
    pub fn service(&self) {
        let now = match os::monotonic_ms() {
            Ok(now) => now,
            Err(error) => {
                self.fail(Error::System(error));
                return;
            }
        };
        if now.saturating_sub(self.last_service.get()) < 10 {
            return;
        }
        self.last_service.set(now);
        let result = {
            let mut player = self.player.borrow_mut();
            match player.as_mut() {
                Some(player) => {
                    let changed = player.tick();
                    let second = player.position_ms() / 1000;
                    if second != self.last_second.get() || player.index() != self.selected.get() {
                        if player.index() != self.selected.get() {
                            self.library.borrow_mut().reveal(player.index());
                        }
                        self.selected.set(player.index());
                        self.last_second.set(second);
                        self.dirty.set(true);
                    }
                    changed
                }
                None => Ok(false),
            }
        };
        match result {
            Ok(true) => self.dirty.set(true),
            Ok(false) => {}
            Err(error) => self.fail(error),
        }
    }
    pub fn take_dirty(&self) -> bool {
        self.dirty.replace(false)
    }
    pub fn trace(&self) {
        let library = self.library.borrow();
        os::println!(
            "music-library: mode={} matches={} offset={} searching={} query={}",
            if self.sources.get() {
                "sources"
            } else {
                "local"
            },
            library.count(),
            library.offset(),
            self.searching.get(),
            library.query()
        );
        let player = self.player.borrow();
        os::println!("music-ui: index={} state={:?} position={} duration={} repeat={} volume={} muted={} stopped={} loaded={}",
            self.selected.get(), player.as_ref().map(Player::state), player.as_ref().map_or(0, Player::position_ms),
            player.as_ref().map_or(0, Player::duration_ms), self.repeating.get(), self.volume.get(),
            self.muted.get(), self.stopped.get(), player.is_some());
        if let Some(player) = player.as_ref() {
            match player.status() {
                Ok(status) => os::println!("music-ui: audio {:?}", status),
                Err(error) => os::eprintln!("music-ui: audio status {:?}", error),
            }
        }
    }
    pub fn draw(&self, row: &mut Row<'_>, r: Rect) {
        let player = self.player.borrow();
        let track = &TRACKS[if self.sources.get() {
            self.source_selection.get()
        } else {
            self.selected.get()
        }];
        let duration = player.as_ref().map_or(0, Player::duration_ms);
        let position = player.as_ref().map_or(0, Player::position_ms);
        let playing = player.as_ref().is_some_and(|p| p.state() == State::Playing);
        row.rect(
            Rect {
                x: r.x + 1,
                y: r.y + 40,
                w: r.w - 2,
                h: r.h - 42,
            },
            0x19232e,
        );
        row.rect(
            Rect {
                x: r.x + 1,
                y: r.y + 40,
                w: 242,
                h: r.h - 42,
            },
            0x232e3c,
        );
        for (index, label) in ["On device", "Sources"].iter().enumerate() {
            let button = Rect {
                x: r.x + 12 + index as i32 * 112,
                y: r.y + 58,
                w: 108,
                h: 28,
            };
            row.icon_round(
                button,
                6,
                if self.sources.get() == (index == 1) {
                    0x225bad
                } else {
                    0x354557
                },
                255,
            );
            row.sized_text(button.x + 8, button.y + 8, label, 0xf0f3fa, 12);
        }
        let library = self.library.borrow();
        let mut count: Text<48> = Text::default();
        write!(
            count,
            "{} / {} complete CC0 songs",
            library.count(),
            TRACKS.len()
        )
        .expect("bounded");
        row.sized_text(r.x + 20, r.y + 91, count.as_str(), 0xb6c1d0, 12);
        row.icon_round(
            Rect {
                x: r.x + 12,
                y: r.y + 108,
                w: 220,
                h: 28,
            },
            5,
            if self.searching.get() {
                0x225bad
            } else {
                0x19232e
            },
            255,
        );
        let query = library.query();
        row.sized_text(
            r.x + 20,
            r.y + 116,
            if query.is_empty() {
                "Search title, artist, license"
            } else {
                &query[query.len().saturating_sub(32)..]
            },
            0xf0f3fa,
            12,
        );
        for list_row in 0..LIBRARY_ROWS {
            let Some(index) = library.row(list_row) else {
                continue;
            };
            let item = &TRACKS[index];
            let item_r = Rect {
                x: r.x + 12,
                y: r.y + 144 + list_row as i32 * 48,
                w: 220,
                h: 44,
            };
            if index
                == if self.sources.get() {
                    self.source_selection.get()
                } else {
                    self.selected.get()
                }
            {
                row.icon_round(item_r, 9, 0x225bad, 255);
            }
            row.text(item_r.x + 12, item_r.y + 5, item.title, 0xf0f3fa);
            row.sized_text(item_r.x + 12, item_r.y + 26, item.artist, 0xbfcddd, 12);
        }
        if library.count() == 0 {
            row.sized_text(r.x + 20, r.y + 158, "No matching recordings.", 0xbfcddd, 12);
        }
        for (index, label) in ["Page up", "Page down"].iter().enumerate() {
            let button = Rect {
                x: r.x + 12 + index as i32 * 112,
                y: r.y + r.h - 102,
                w: 108,
                h: 28,
            };
            row.icon_round(button, 5, 0x354557, 255);
            row.sized_text(button.x + 8, button.y + 8, label, 0xf0f3fa, 12);
        }
        row.sized_text(
            r.x + 20,
            r.y + r.h - 60,
            "Local MP2 / no account needed",
            0xa8b8ca,
            12,
        );
        let left = r.x + 266;
        let art = Rect {
            x: left,
            y: r.y + 68,
            w: 150,
            h: 150,
        };
        let t =
            ((row.physical_y - art.y * row.scale) * 255 / (art.h * row.scale)).clamp(0, 255) as u8;
        row.icon_round(art, 16, ui::blend(0xe5678b, 0x6554b1, t), 255);
        row.line(
            (art.x + 67, art.y + 44),
            (art.x + 67, art.y + 104),
            0xffffff,
        );
        row.line(
            (art.x + 101, art.y + 34),
            (art.x + 101, art.y + 94),
            0xffffff,
        );
        row.line(
            (art.x + 67, art.y + 44),
            (art.x + 101, art.y + 34),
            0xffffff,
        );
        row.icon_round(
            Rect {
                x: art.x + 45,
                y: art.y + 98,
                w: 24,
                h: 16,
            },
            8,
            0xffffff,
            255,
        );
        row.icon_round(
            Rect {
                x: art.x + 79,
                y: art.y + 88,
                w: 24,
                h: 16,
            },
            8,
            0xffffff,
            255,
        );
        row.text(left + 174, r.y + 88, track.title, 0xf5f5fa);
        row.text(left + 174, r.y + 118, track.artist, 0xc3ccdc);
        row.sized_text(left + 174, r.y + 148, track.license, 0x9fb3cb, 12);
        if self.sources.get() {
            row.sized_text(
                left + 174,
                r.y + 176,
                "Official online source",
                0xc3ccdc,
                12,
            );
            row.sized_text(left, r.y + 246, track.source, 0x9fb3cb, 12);
            row.sized_text(
                left,
                r.y + 274,
                "https://creativecommons.org/publicdomain/zero/1.0/",
                0x9fb3cb,
                12,
            );
            let mut format: Text<96> = Text::default();
            write!(
                format,
                "Original {} / local copy MP2",
                track.original_format
            )
            .expect("bounded");
            row.sized_text(left, r.y + 312, format.as_str(), 0xc3ccdc, 12);
            row.sized_text(
                left,
                r.y + 338,
                "Online streaming is not supported by this decoder.",
                0xc3ccdc,
                12,
            );
            row.sized_text(
                left,
                r.y + 364,
                "Sources are verified metadata, not a live web catalog.",
                0xc3ccdc,
                12,
            );
            row.sized_text(
                left,
                r.y + 390,
                "Use On device for complete offline recordings.",
                0xc3ccdc,
                12,
            );
            row.sized_text(
                r.x + 16,
                r.y + r.h - 24,
                "Sources browsing does not load a URL or interrupt local audio.",
                0xbac6d6,
                12,
            );
            return;
        }
        row.sized_text(
            left + 174,
            r.y + 176,
            match player.as_ref().map(Player::state) {
                None => "Not loaded",
                Some(State::Error) => "Playback error",
                Some(State::Ended) => "Ended",
                _ if self.stopped.get() => "Stopped",
                _ if playing => "Playing",
                _ => "Paused / ready",
            },
            0xc3ccdc,
            12,
        );
        let progress = Self::progress(r);
        row.icon_round(
            Rect {
                y: progress.y + 6,
                h: 6,
                ..progress
            },
            3,
            0x465467,
            255,
        );
        if duration != 0 {
            row.icon_round(
                Rect {
                    y: progress.y + 6,
                    h: 6,
                    w: (progress.w as u64 * position / duration) as i32,
                    ..progress
                },
                3,
                0x8dafed,
                255,
            );
        }
        let mut time: Text<64> = Text::default();
        write!(
            time,
            "{}:{:02} / {}:{:02}",
            position / 60000,
            position / 1000 % 60,
            duration / 60000,
            duration / 1000 % 60
        )
        .expect("bounded");
        row.sized_text(progress.x, progress.y - 20, time.as_str(), 0xbac6d6, 12);
        for (index, label) in [
            "Prev",
            if playing { "Pause" } else { "Play" },
            "Next",
            "Stop",
            if self.repeating.get() {
                "R: on"
            } else {
                "Repeat"
            },
        ]
        .iter()
        .enumerate()
        {
            let button = Self::button(r, index as i32);
            row.icon_round(button, 8, if index == 1 { 0x225bad } else { 0x354557 }, 255);
            row.text(button.x + 8, button.y + 9, label, 0xf5f5fa);
        }
        let volume = Rect {
            x: left,
            y: r.y + r.h - 60,
            w: 220,
            h: 6,
        };
        row.icon_round(volume, 3, 0x465467, 255);
        row.icon_round(
            Rect {
                w: volume.w * self.volume.get() as i32 / 1000,
                ..volume
            },
            3,
            0x8dafed,
            255,
        );
        row.text(
            left + 240,
            volume.y - 6,
            if self.muted.get() { "Unmute" } else { "Mute" },
            0xf0f3fa,
        );
        row.sized_text(
            r.x + 16,
            r.y + r.h - 24,
            self.status.borrow().as_str(),
            0xbac6d6,
            12,
        );
    }
}
