//! Bounded software MPEG-1 video playback. No hardware audio output is implied.
use core::{
    ffi::c_void,
    ptr::NonNull,
    sync::atomic::{AtomicBool, Ordering},
};

pub mod audio;
pub mod container;
pub mod hls;
pub mod source;
#[cfg(target_os = "none")]
pub mod session;
#[cfg(target_os = "none")]
pub mod native;
#[cfg(test)]
mod tests;

pub const INPUT_LIMIT: usize = 1024 * 1024;
pub const ARENA_SIZE: usize = 512 * 1024;
pub const RGB_SIZE: usize = 320 * 240 * 3;
pub const OWNED_PAGES: usize = (INPUT_LIMIT + ARENA_SIZE + RGB_SIZE * 2 + 4095) / 4096;
#[cfg(not(target_os = "none"))]
const OWNED_BYTES: usize = OWNED_PAGES * 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Allocation,
    Busy,
    Limit,
    Format,
    Decode,
    Decoder(i32),
    Seek,
    Clock,
    Network,
    System(i64),
    ProfileDisabled,
    UnsupportedInterleave,
}
impl core::fmt::Display for Error {
    fn fmt(&self, out: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::UnsupportedInterleave => {
                out.write_str("UnsupportedInterleave: WebM video blocks audio before track end")
            }
            _ => write!(out, "{self:?}"),
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Paused,
    Playing,
    Ended,
    Error,
}
#[derive(Clone, Copy, Default, Debug)]
pub struct Stats {
    pub decoded: u64,
    pub presented: u64,
    pub dropped: u64,
    pub late_frames: u64,
    pub max_lateness_ms: u64,
}
pub struct Frame<'a> {
    pub rgb: &'a [u8],
    pub width: u32,
    pub height: u32,
    pub stride: usize,
}

/// Opt-in native guest TSC intervals, including preemption; not physical CPU cycles.
#[cfg(target_os = "none")]
#[derive(Clone, Copy, Default, Debug)]
pub struct Profile {
    pub decode_ticks: u64,
    pub rgb_ticks: u64,
    pub decoded: u64,
    pub converted: u64,
    pub copy_ticks: u64,
    pub copied: u64,
}
#[cfg(target_os = "none")]
pub fn profile_ticks() -> u64 {
    let (low, high): (u32, u32);
    unsafe {
        core::arch::asm!("lfence", "rdtsc", out("eax") low, out("edx") high,
            options(nostack, preserves_flags));
    }
    (high as u64) << 32 | low as u64
}

unsafe extern "C" {
    fn minik_media_open(
        arena: *mut u8,
        capacity: usize,
        input: *mut u8,
        length: usize,
        width: *mut u32,
        height: *mut u32,
        rate: *mut f64,
    ) -> *mut c_void;
    fn minik_media_next(handle: *mut c_void, rgb: *mut u8, capacity: usize, time: *mut f64) -> i32;
    fn minik_media_rewind(handle: *mut c_void);
    #[cfg(target_os = "none")]
    fn minik_media_profile(handle: *mut c_void, values: *mut u64, reset: i32);
}
static DECODER_LOCK: AtomicBool = AtomicBool::new(false);
struct Guard;
impl Guard {
    fn enter() -> Result<Self, Error> {
        DECODER_LOCK
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .map(|_| Self)
            .map_err(|_| Error::Busy)
    }
}
impl Drop for Guard {
    fn drop(&mut self) {
        DECODER_LOCK.store(false, Ordering::Release);
    }
}

struct Memory(NonNull<u8>);
impl Memory {
    fn new() -> Result<Self, Error> {
        #[cfg(target_os = "none")]
        let pointer =
            minik_user::memory::reserve(OWNED_PAGES, minik_user::VM_READ | minik_user::VM_WRITE)
                .map_err(Error::System)? as *mut u8;
        #[cfg(not(target_os = "none"))]
        let pointer = {
            extern crate std;
            unsafe {
                std::alloc::alloc_zeroed(
                    std::alloc::Layout::from_size_align(OWNED_BYTES, 4096).unwrap(),
                )
            }
        };
        NonNull::new(pointer).map(Self).ok_or(Error::Allocation)
    }
    fn pointer(&self, offset: usize) -> *mut u8 {
        unsafe { self.0.as_ptr().add(offset) }
    }
}
impl Drop for Memory {
    fn drop(&mut self) {
        #[cfg(target_os = "none")]
        if let Err(error) = minik_user::memory::unmap(self.0.as_ptr() as u64, OWNED_PAGES) {
            minik_user::eprintln!(
                "media unmap: {} ({error})",
                minik_user::error_message(error)
            );
        }
        #[cfg(not(target_os = "none"))]
        {
            extern crate std;
            unsafe {
                std::alloc::dealloc(
                    self.0.as_ptr(),
                    std::alloc::Layout::from_size_align(OWNED_BYTES, 4096).unwrap(),
                );
            }
        }
    }
}

pub struct Player {
    memory: Memory,
    decoder: NonNull<c_void>,
    width: u32,
    height: u32,
    frame_interval_ms: u64,
    state: State,
    stats: Stats,
    current_ms: u64,
    duration_ms: u64,
    anchor_ms: u64,
    anchor_position: u64,
    last_clock: u64,
    has_frame: bool,
    pending: bool,
    pending_ms: u64,
    #[cfg(target_os = "none")]
    profiling: bool,
    #[cfg(target_os = "none")]
    copy_ticks: u64,
    #[cfg(target_os = "none")]
    copied: u64,
    #[cfg(target_os = "none")]
    audio: Option<audio::Playback>,
    #[cfg(target_os = "none")]
    audio_error: Option<Error>,
    #[cfg(target_os = "none")]
    audio_tail: bool,
}
#[cfg(target_os = "none")]
impl Drop for Player {
    fn drop(&mut self) {
        drop(self.audio.take());
    }
}

impl Player {
    /// Copies and demultiplexes a complete short PS or TS clip, or an elementary stream.
    pub fn open_bytes(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.is_empty() || bytes.len() > INPUT_LIMIT {
            return Err(Error::Limit);
        }
        let memory = Memory::new()?;
        let output = unsafe { core::slice::from_raw_parts_mut(memory.pointer(0), INPUT_LIMIT) };
        let len = container::video(bytes, output)?;
        container::validate_sequence(&output[..len])?;
        let _guard = Guard::enter()?;
        let (mut width, mut height) = (0, 0);
        let mut rate = 0.0;
        let decoder = NonNull::new(unsafe {
            minik_media_open(
                memory.pointer(INPUT_LIMIT),
                ARENA_SIZE,
                memory.pointer(0),
                len,
                &mut width,
                &mut height,
                &mut rate,
            )
        })
        .ok_or(Error::Decode)?;
        if !rate.is_finite() || rate <= 0.0 {
            return Err(Error::Decode);
        }
        drop(_guard);
        let pictures = output[..len]
            .windows(4)
            .filter(|bytes| *bytes == [0, 0, 1, 0])
            .count();
        let duration_ms = (pictures as f64 * 1000.0 / rate) as u64;
        #[cfg(target_os = "none")]
        let audio = audio::Decoder::program(bytes)?.map(audio::Playback::new);
        Ok(Self {
            memory,
            decoder,
            width,
            height,
            frame_interval_ms: ((1000.0 / rate) as u64).max(1),
            state: State::Paused,
            stats: Stats::default(),
            current_ms: 0,
            duration_ms,
            anchor_ms: 0,
            anchor_position: 0,
            last_clock: 0,
            has_frame: false,
            pending: false,
            pending_ms: 0,
            #[cfg(target_os = "none")]
            profiling: false,
            #[cfg(target_os = "none")]
            copy_ticks: 0,
            #[cfg(target_os = "none")]
            copied: 0,
            #[cfg(target_os = "none")]
            audio,
            #[cfg(target_os = "none")]
            audio_error: None,
            #[cfg(target_os = "none")]
            audio_tail: false,
        })
    }
    #[cfg(target_os = "none")]
    pub fn begin_profile(&mut self) -> Result<(), Error> {
        let _guard = Guard::enter()?;
        let mut values = [0u64; 4];
        unsafe { minik_media_profile(self.decoder.as_ptr(), values.as_mut_ptr(), 1) };
        self.profiling = true;
        self.copy_ticks = 0;
        self.copied = 0;
        Ok(())
    }
    #[cfg(target_os = "none")]
    pub fn profile(&self) -> Result<Profile, Error> {
        if !self.profiling {
            return Err(Error::ProfileDisabled);
        }
        let _guard = Guard::enter()?;
        let mut values = [0u64; 4];
        unsafe { minik_media_profile(self.decoder.as_ptr(), values.as_mut_ptr(), 0) };
        Ok(Profile {
            decode_ticks: values[0],
            rgb_ticks: values[1],
            decoded: values[2],
            converted: values[3],
            copy_ticks: self.copy_ticks,
            copied: self.copied,
        })
    }
    pub fn state(&self) -> State {
        self.state
    }
    pub fn stats(&self) -> Stats {
        self.stats
    }
    pub fn current_time_ms(&self) -> u64 {
        self.current_ms
    }
    /// Nominal sequence-rate duration; decoding errors remain explicit.
    pub fn duration_ms(&self) -> u64 {
        self.duration_ms
    }
    pub fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }
    pub fn audio_supported(&self) -> bool {
        #[cfg(target_os = "none")]
        {
            self.audio.as_ref().is_some_and(audio::Playback::supported)
        }
        #[cfg(not(target_os = "none"))]
        {
            false
        }
    }
    #[cfg(target_os = "none")]
    pub fn audio_present(&self) -> bool {
        self.audio.is_some()
    }
    #[cfg(target_os = "none")]
    pub fn audio_error(&self) -> Option<Error> {
        self.audio_error
    }
    #[cfg(target_os = "none")]
    pub fn enable_audio(&mut self) -> Result<(), Error> {
        if let Some(audio) = &mut self.audio {
            if let Err(error) = audio.attach() {
                self.audio_error = Some(error);
                return Err(error);
            }
        }
        Ok(())
    }
    #[cfg(target_os = "none")]
    pub fn audio_status(&self) -> Result<minik_user::AudioStatus, Error> {
        self.audio.as_ref().ok_or(Error::Decode)?.status()
    }
    #[cfg(target_os = "none")]
    pub fn set_volume(&mut self, volume: u16, muted: bool) -> Result<(), Error> {
        if volume > 1000 {
            return Err(Error::Limit);
        }
        if let Some(audio) = self.audio.as_ref() {
            if !audio.supported() {
                return Err(self
                    .audio_error
                    .unwrap_or(Error::System(minik_user::UNAVAILABLE)));
            }
            audio.volume(volume, muted)?;
        }
        Ok(())
    }
    pub fn frame(&self) -> Option<Frame<'_>> {
        self.has_frame.then(|| Frame {
            rgb: unsafe {
                core::slice::from_raw_parts(
                    self.memory.pointer(INPUT_LIMIT + ARENA_SIZE + RGB_SIZE),
                    self.width as usize * self.height as usize * 3,
                )
            },
            width: self.width,
            height: self.height,
            stride: self.width as usize * 3,
        })
    }
    fn clock(&mut self, now: u64) -> Result<(), Error> {
        if now < self.last_clock {
            return Err(Error::Clock);
        }
        self.last_clock = now;
        Ok(())
    }
    pub fn play(&mut self, now: u64) -> Result<(), Error> {
        self.clock(now)?;
        if self.state == State::Error {
            return Err(Error::Decode);
        }
        if self.state == State::Ended {
            self.seek_ms(0, now)?;
        }
        if self.state != State::Playing {
            #[cfg(target_os = "none")]
            if let Some(audio) = self.audio.as_mut().filter(|audio| audio.supported()) {
                audio.play()?;
            }
            self.anchor_ms = now;
            self.anchor_position = self.current_ms;
            self.state = State::Playing;
        }
        Ok(())
    }
    pub fn pause(&mut self, now: u64) -> Result<(), Error> {
        if self.state == State::Playing {
            self.tick(now)?;
        } else {
            self.clock(now)?;
        }
        if self.state != State::Ended && self.state != State::Error {
            #[cfg(target_os = "none")]
            if let Some(audio) = self.audio.as_ref().filter(|audio| audio.supported()) {
                audio.pause()?;
            }
            self.state = State::Paused;
        }
        Ok(())
    }
    fn decode(&mut self) -> Result<bool, Error> {
        let _guard = Guard::enter()?;
        let mut seconds = 0.0;
        let result = unsafe {
            minik_media_next(
                self.decoder.as_ptr(),
                self.memory.pointer(INPUT_LIMIT + ARENA_SIZE),
                RGB_SIZE,
                &mut seconds,
            )
        };
        if result < 0 {
            self.state = State::Error;
            return Err(Error::Decoder(result));
        }
        if !seconds.is_finite() || seconds < 0.0 {
            self.state = State::Error;
            return Err(Error::Decode);
        }
        if result == 0 {
            self.duration_ms = self.duration_ms.max(
                self.pending_ms
                    .max(self.current_ms)
                    .saturating_add(self.frame_interval_ms),
            );
            self.state = State::Ended;
            return Ok(false);
        }
        self.pending_ms = (seconds * 1000.0) as u64;
        self.stats.decoded += 1;
        self.pending = true;
        Ok(true)
    }
    /// Decodes at most eight frames per call; never performs network I/O.
    pub fn tick(&mut self, now: u64) -> Result<bool, Error> {
        self.clock(now)?;
        if self.state != State::Playing {
            return Ok(false);
        }
        let target = self.anchor_position.saturating_add(now - self.anchor_ms);
        #[cfg(target_os = "none")]
        let target = if let Some(audio) = self.audio.as_mut().filter(|audio| audio.supported()) {
            match audio.pump() {
                Ok(time) => {
                    if !self.audio_tail && audio.status()?.flags & minik_user::AUDIO_DRAINED != 0 {
                        self.audio_tail = true;
                        self.anchor_ms = now;
                        self.anchor_position = time;
                    }
                    if self.audio_tail {
                        self.anchor_position.saturating_add(now - self.anchor_ms)
                    } else {
                        time
                    }
                }
                Err(error) => {
                    self.audio_error = Some(error);
                    self.state = State::Error;
                    return Err(error);
                }
            }
        } else {
            target
        };
        let mut changed = false;
        for _ in 0..8 {
            if !self.pending && !self.decode()? {
                if target < self.duration_ms {
                    self.state = State::Playing;
                } else {
                    self.current_ms = self.duration_ms;
                    #[cfg(target_os = "none")]
                    if let Some(audio) = self.audio.as_ref().filter(|audio| audio.supported()) {
                        audio.pause()?;
                    }
                }
                break;
            }
            if self.pending_ms > target {
                break;
            }
            let late = target - self.pending_ms;
            self.stats.max_lateness_ms = self.stats.max_lateness_ms.max(late);
            if late > 50 {
                self.stats.late_frames += 1;
            }
            if changed {
                self.stats.dropped += 1;
            }
            self.current_ms = self.pending_ms;
            #[cfg(target_os = "none")]
            let copy_start = if self.profiling { profile_ticks() } else { 0 };
            unsafe {
                core::ptr::copy_nonoverlapping(
                    self.memory.pointer(INPUT_LIMIT + ARENA_SIZE),
                    self.memory.pointer(INPUT_LIMIT + ARENA_SIZE + RGB_SIZE),
                    self.width as usize * self.height as usize * 3,
                );
            }
            #[cfg(target_os = "none")]
            if self.profiling {
                self.copy_ticks += profile_ticks() - copy_start;
                self.copied += 1;
            }
            self.pending = false;
            self.has_frame = true;
            changed = true;
        }
        if changed {
            self.stats.presented += 1;
        }
        Ok(changed)
    }
    /// Short-clip seek rewinds and decodes up to 1800 frames. No unbounded scan.
    pub fn seek_ms(&mut self, position: u64, now: u64) -> Result<(), Error> {
        self.clock(now)?;
        if position > 60_000 || position > self.duration_ms {
            return Err(Error::Seek);
        }
        {
            let _guard = Guard::enter()?;
            unsafe {
                minik_media_rewind(self.decoder.as_ptr());
            }
        }
        let playing = self.state == State::Playing;
        self.state = State::Paused;
        self.pending = false;
        self.has_frame = false;
        self.current_ms = 0;
        for _ in 0..1800 {
            if !self.decode()? {
                if self.has_frame && position == self.duration_ms {
                    unsafe {
                        core::ptr::copy_nonoverlapping(
                            self.memory.pointer(INPUT_LIMIT + ARENA_SIZE),
                            self.memory.pointer(INPUT_LIMIT + ARENA_SIZE + RGB_SIZE),
                            self.width as usize * self.height as usize * 3,
                        );
                    }
                    self.current_ms = self.duration_ms;
                    #[cfg(target_os = "none")]
                    if let Some(audio) = self.audio.as_mut().filter(|audio| audio.supported()) {
                        audio.seek(self.current_ms)?;
                    }
                    #[cfg(target_os = "none")]
                    {
                        self.audio_tail = false;
                    }
                    return Ok(());
                }
                return Err(Error::Seek);
            }
            self.current_ms = self.pending_ms;
            self.has_frame = true;
            self.pending = false;
            if self.current_ms >= position {
                unsafe {
                    core::ptr::copy_nonoverlapping(
                        self.memory.pointer(INPUT_LIMIT + ARENA_SIZE),
                        self.memory.pointer(INPUT_LIMIT + ARENA_SIZE + RGB_SIZE),
                        self.width as usize * self.height as usize * 3,
                    );
                }
                self.anchor_ms = now;
                self.anchor_position = self.current_ms;
                self.state = if playing {
                    State::Playing
                } else {
                    State::Paused
                };
                #[cfg(target_os = "none")]
                if let Some(audio) = self.audio.as_mut().filter(|audio| audio.supported()) {
                    audio.seek(self.current_ms)?;
                    if playing {
                        audio.play()?;
                    }
                }
                #[cfg(target_os = "none")]
                {
                    self.audio_tail = false;
                }
                return Ok(());
            }
        }
        self.state = State::Error;
        Err(Error::Seek)
    }
}
