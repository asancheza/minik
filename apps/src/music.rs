//! Small native playlist; one decoder/output lease, no Display or network owner.
pub struct Track {
    pub title: &'static str,
    pub artist: &'static str,
    pub path: &'static str,
    pub license: &'static str,
}
pub const TRACKS: [Track; 3] = [
    Track {
        title: "Final Bell",
        artist: "pauliuw",
        path: "/data/music/final-bell.mp2",
        license: "CC0-1.0",
    },
    Track {
        title: "Night",
        artist: "pauliuw",
        path: "/data/music/night.mp2",
        license: "CC0-1.0",
    },
    Track {
        title: "Inspiration",
        artist: "pauliuw",
        path: "/data/music/inspiration.mp2",
        license: "CC0-1.0",
    },
];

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
