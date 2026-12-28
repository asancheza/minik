//! Small native playlist; one decoder/output lease, no Display or network owner.
pub struct Track {
    pub title: &'static str,
    pub artist: &'static str,
    pub path: &'static str,
    pub license: &'static str,
    pub source: &'static str,
    pub original_format: &'static str,
}
pub const TRACKS: [Track; 12] = [
    Track {
        title: "Final Bell",
        artist: "pauliuw",
        path: "/data/music/final-bell.mp2",
        license: "CC0-1.0",
        source: "https://opengameart.org/content/instrumental-music3",
        original_format: "MP3",
    },
    Track {
        title: "Night",
        artist: "pauliuw",
        path: "/data/music/night.mp2",
        license: "CC0-1.0",
        source: "https://opengameart.org/content/instrumental-music3",
        original_format: "MP3",
    },
    Track {
        title: "Inspiration",
        artist: "pauliuw",
        path: "/data/music/inspiration.mp2",
        license: "CC0-1.0",
        source: "https://opengameart.org/content/instrumental-music3",
        original_format: "MP3",
    },
    Track {
        title: "The Field Of Dreams",
        artist: "pauliuw",
        path: "/data/music/field-of-dreams.mp2",
        license: "CC0-1.0",
        source: "https://opengameart.org/content/the-field-of-dreams",
        original_format: "MP3",
    },
    Track {
        title: "Bossa Nova",
        artist: "Joth",
        path: "/data/music/bossa-nova.mp2",
        license: "CC0-1.0",
        source: "https://opengameart.org/content/bossa-nova",
        original_format: "MP3",
    },
    Track {
        title: "Two Left Socks",
        artist: "congusbongus",
        path: "/data/music/two-left-socks.mp2",
        license: "CC0-1.0",
        source: "https://opengameart.org/content/two-left-socks",
        original_format: "OGG",
    },
    Track {
        title: "Funked Up",
        artist: "Joth",
        path: "/data/music/funked-up.mp2",
        license: "CC0-1.0",
        source: "https://opengameart.org/content/funked-up",
        original_format: "MP3",
    },
    Track {
        title: "Sector",
        artist: "SRG774",
        path: "/data/music/sector.mp2",
        license: "CC0-1.0",
        source: "https://opengameart.org/content/dark-sci-fi-audio-pack",
        original_format: "MP3",
    },
    Track {
        title: "Airy",
        artist: "SRG774",
        path: "/data/music/airy.mp2",
        license: "CC0-1.0",
        source: "https://opengameart.org/content/dark-sci-fi-audio-pack",
        original_format: "MP3",
    },
    Track {
        title: "Pulse",
        artist: "SRG774",
        path: "/data/music/pulse.mp2",
        license: "CC0-1.0",
        source: "https://opengameart.org/content/dark-sci-fi-audio-pack",
        original_format: "MP3",
    },
    Track {
        title: "Urgent",
        artist: "SRG774",
        path: "/data/music/urgent.mp2",
        license: "CC0-1.0",
        source: "https://opengameart.org/content/dark-sci-fi-audio-pack",
        original_format: "MP3",
    },
    Track {
        title: "Transmission",
        artist: "SRG774",
        path: "/data/music/transmission.mp2",
        license: "CC0-1.0",
        source: "https://opengameart.org/content/dark-sci-fi-audio-pack",
        original_format: "MP3",
    },
];

pub const LIBRARY_ROWS: usize = 5;

#[derive(Default)]
pub struct Library {
    query: crate::desktop::Text<48>,
    offset: usize,
}
impl Library {
    pub fn query(&self) -> &str {
        self.query.as_str()
    }
    pub fn push(&mut self, byte: u8) -> bool {
        if !self.query.push(byte) {
            return false;
        }
        self.offset = 0;
        true
    }
    pub fn backspace(&mut self) {
        self.query.pop();
        self.offset = 0;
    }
    pub fn clear(&mut self) {
        self.query.set("").expect("empty");
        self.offset = 0;
    }
    fn matches(&self, track: &Track) -> bool {
        let query = self.query.as_str().as_bytes();
        query.is_empty()
            || [track.title, track.artist, track.license]
                .iter()
                .any(|value| {
                    value
                        .as_bytes()
                        .windows(query.len())
                        .any(|part| part.eq_ignore_ascii_case(query))
                })
    }
    pub fn count(&self) -> usize {
        TRACKS.iter().filter(|track| self.matches(track)).count()
    }
    pub fn offset(&self) -> usize {
        self.offset
    }
    pub fn row(&self, row: usize) -> Option<usize> {
        if row >= LIBRARY_ROWS {
            return None;
        }
        self.at(self.offset + row)
    }
    fn at(&self, position: usize) -> Option<usize> {
        TRACKS
            .iter()
            .enumerate()
            .filter(|(_, track)| self.matches(track))
            .nth(position)
            .map(|(index, _)| index)
    }
    pub fn scroll(&mut self, down: bool) {
        self.offset = if down {
            self.offset.saturating_add(LIBRARY_ROWS)
        } else {
            self.offset.saturating_sub(LIBRARY_ROWS)
        }
        .min(self.count().saturating_sub(LIBRARY_ROWS));
    }
    pub fn adjacent(&mut self, current: usize, down: bool) -> Option<usize> {
        let count = self.count();
        if count == 0 {
            return None;
        }
        let position = (0..count).find(|&position| self.at(position) == Some(current));
        let next = match position {
            Some(position) if down => (position + 1) % count,
            Some(position) => (position + count - 1) % count,
            None => 0,
        };
        let index = self.at(next)?;
        self.reveal(index);
        Some(index)
    }
    pub fn reveal(&mut self, index: usize) {
        if let Some(position) = (0..self.count()).find(|&position| self.at(position) == Some(index))
        {
            if position < self.offset {
                self.offset = position;
            } else if position >= self.offset + LIBRARY_ROWS {
                self.offset = position + 1 - LIBRARY_ROWS;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_title_artist_license_and_empty_results() {
        let mut library = Library::default();
        for byte in b"bOsSa" {
            assert!(library.push(*byte));
        }
        assert_eq!(library.count(), 1);
        assert_eq!(library.row(0), Some(4));
        library.clear();
        for byte in b"SRG774" {
            assert!(library.push(*byte));
        }
        assert_eq!(library.count(), 5);
        assert_eq!(library.adjacent(0, true), Some(7));
        assert_eq!(library.adjacent(11, true), Some(7));
        library.clear();
        for byte in b"cc0-1.0" {
            assert!(library.push(*byte));
        }
        assert_eq!(library.count(), TRACKS.len());
        assert!(library.push(b'?'));
        assert_eq!(library.count(), 0);
        assert_eq!(library.row(0), None);
        assert_eq!(library.adjacent(0, true), None);
        library.backspace();
        assert_eq!(library.count(), TRACKS.len());
    }

    #[test]
    fn paging_selection_and_query_changes_stay_bounded() {
        let mut library = Library::default();
        library.scroll(true);
        assert_eq!(library.row(0), Some(5));
        library.scroll(true);
        assert_eq!(library.row(4), Some(11));
        library.scroll(true);
        assert_eq!(library.offset(), 7);
        assert_eq!(library.row(5), None);
        assert_eq!(library.adjacent(11, true), Some(0));
        assert_eq!(library.offset(), 0);
        assert_eq!(library.adjacent(0, false), Some(11));
        assert_eq!(library.offset(), 7);
        assert!(library.push(b'x'));
        assert_eq!(library.offset(), 0);
        library.clear();
        for _ in 0..48 {
            assert!(library.push(b'a'));
        }
        assert!(!library.push(b'b'));
        assert!(!library.push(0xff));
        assert_eq!(library.query().len(), 48);
    }
}

#[cfg(target_os = "none")]
mod native {
    use super::TRACKS;
    use crate::media::{
        audio::{Decoder, Playback, MUSIC_INPUT_LIMIT},
        Error, State,
    };
    use minik_user as os;
    struct Input(u64);
    impl Drop for Input {
        fn drop(&mut self) {
            if let Err(error) = os::memory::unmap(self.0, MUSIC_INPUT_LIMIT / 4096) {
                os::eprintln!("music input unmap: {error}");
            }
        }
    }
    fn load(index: usize) -> Result<Playback, Error> {
        let track = TRACKS.get(index).ok_or(Error::Limit)?;
        let input = Input(
            os::memory::reserve(MUSIC_INPUT_LIMIT / 4096, os::VM_READ | os::VM_WRITE)
                .map_err(Error::System)?,
        );
        let bytes =
            unsafe { core::slice::from_raw_parts_mut(input.0 as *mut u8, MUSIC_INPUT_LIMIT) };
        let fd = os::open(track.path, os::OPEN_READ).map_err(Error::System)?;
        let read = (|| {
            let mut used = 0;
            while used < bytes.len() {
                let count = os::read(fd, &mut bytes[used..])?;
                if count == 0 {
                    return Ok(used);
                }
                used += count;
            }
            let mut extra = [0];
            if os::read(fd, &mut extra)? != 0 {
                return Err(os::TOO_LARGE);
            }
            Ok(used)
        })();
        let closed = os::close(fd);
        let length = read.map_err(Error::System)?;
        closed.map_err(Error::System)?;
        let decoder = Decoder::open_music(&bytes[..length])?;
        drop(input);
        let mut playback = Playback::new(decoder);
        playback.attach()?;
        Ok(playback)
    }
    pub struct Player {
        playback: Option<Playback>,
        index: usize,
        state: State,
        position: u64,
        volume: u16,
        muted: bool,
        repeat: bool,
    }
    impl Player {
        pub fn open(index: usize) -> Result<Self, Error> {
            Ok(Self {
                playback: Some(load(index)?),
                index,
                state: State::Paused,
                position: 0,
                volume: 1000,
                muted: false,
                repeat: false,
            })
        }
        fn audio(&self) -> Result<&Playback, Error> {
            self.playback.as_ref().ok_or(Error::Decode)
        }
        fn audio_mut(&mut self) -> Result<&mut Playback, Error> {
            self.playback.as_mut().ok_or(Error::Decode)
        }
        pub fn index(&self) -> usize {
            self.index
        }
        pub fn state(&self) -> State {
            self.state
        }
        pub fn position_ms(&self) -> u64 {
            self.position
        }
        pub fn duration_ms(&self) -> u64 {
            self.playback
                .as_ref()
                .map_or(0, |p| p.decoder.total_frames() / 48)
        }
        pub fn repeating(&self) -> bool {
            self.repeat
        }
        pub fn set_repeat(&mut self, repeat: bool) {
            self.repeat = repeat;
        }
        pub fn status(&self) -> Result<os::AudioStatus, Error> {
            self.audio()?.status()
        }
        pub fn select(&mut self, index: usize) -> Result<(), Error> {
            if index >= TRACKS.len() {
                return Err(Error::Limit);
            }
            let playing = self.state == State::Playing;
            drop(self.playback.take());
            self.state = State::Error;
            let audio = load(index)?;
            audio.volume(self.volume, self.muted)?;
            self.playback = Some(audio);
            self.index = index;
            self.position = 0;
            self.state = State::Paused;
            if playing {
                self.play()?;
            }
            Ok(())
        }
        pub fn next(&mut self) -> Result<(), Error> {
            self.select((self.index + 1) % TRACKS.len())
        }
        pub fn previous(&mut self) -> Result<(), Error> {
            self.select((self.index + TRACKS.len() - 1) % TRACKS.len())
        }
        pub fn play(&mut self) -> Result<(), Error> {
            if self.state == State::Ended {
                self.seek_ms(0)?;
            }
            self.audio_mut()?.play()?;
            self.state = State::Playing;
            Ok(())
        }
        pub fn pause(&mut self) -> Result<(), Error> {
            self.audio()?.pause()?;
            self.state = State::Paused;
            Ok(())
        }
        pub fn stop(&mut self) -> Result<(), Error> {
            self.pause()?;
            self.seek_ms(0)
        }
        pub fn seek_ms(&mut self, milliseconds: u64) -> Result<(), Error> {
            if milliseconds > self.duration_ms() {
                return Err(Error::Seek);
            }
            let playing = self.state == State::Playing;
            self.audio_mut()?.seek(milliseconds)?;
            self.position = milliseconds;
            self.state = if milliseconds == self.duration_ms() {
                State::Ended
            } else {
                State::Paused
            };
            if playing && self.state != State::Ended {
                self.play()?;
            }
            Ok(())
        }
        pub fn set_volume(&mut self, volume: u16, muted: bool) -> Result<(), Error> {
            self.audio()?.volume(volume, muted)?;
            self.volume = volume;
            self.muted = muted;
            Ok(())
        }
        pub fn tick(&mut self) -> Result<bool, Error> {
            if self.state != State::Playing {
                return Ok(false);
            }
            let result = self.audio_mut()?.pump();
            let position = match result {
                Ok(position) => position,
                Err(error) => {
                    self.state = State::Error;
                    return Err(error);
                }
            };
            self.position = position.min(self.duration_ms());
            if self.status()?.flags & os::AUDIO_DRAINED == 0 {
                return Ok(false);
            }
            if self.repeat {
                self.seek_ms(0)?;
                self.play()?;
            } else if self.index + 1 < TRACKS.len() {
                self.next()?;
            } else {
                self.state = State::Ended;
                self.position = self.duration_ms();
            }
            Ok(true)
        }
    }
}
#[cfg(target_os = "none")]
pub use native::Player;
