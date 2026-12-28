//! Opt-in, bounded WebM VP9 profile-0 / stereo Opus backend, with no network owner.
use crate::media::{Error, Frame};
use core::{
    ffi::c_void,
    ptr::NonNull,
    sync::atomic::{AtomicBool, Ordering},
};

pub const INPUT_LIMIT: usize = 1024 * 1024;
const ARENA: usize = 4 * 1024 * 1024;
pub const RGB_LIMIT: usize = 320 * 240 * 3;
static LOCK: AtomicBool = AtomicBool::new(false);
struct Guard;
impl Guard {
    fn enter() -> Result<Self, Error> {
        LOCK.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .map(|_| Self)
            .map_err(|_| Error::Busy)
    }
}
impl Drop for Guard {
    fn drop(&mut self) {
        LOCK.store(false, Ordering::Release);
    }
}
unsafe extern "C" {
    fn minik_modern_header_size() -> usize;
    fn minik_modern_open(
        memory: *mut u8,
        capacity: usize,
        input: *const u8,
        length: usize,
        error: *mut i32,
    ) -> *mut c_void;
    fn minik_modern_next(handle: *mut c_void, pts: *mut u64, samples: *mut usize) -> i32;
    fn minik_modern_info(handle: *mut c_void, values: *mut u64);
    fn minik_modern_rgb(handle: *mut c_void) -> *const u8;
    fn minik_modern_pcm(handle: *mut c_void) -> *const i16;
    fn minik_modern_close(handle: *mut c_void);
}
struct Memory {
    pointer: NonNull<u8>,
    pages: usize,
}
impl Memory {
    fn new(bytes: usize) -> Result<Self, Error> {
        let pages = bytes.checked_add(4095).ok_or(Error::Limit)? / 4096;
        #[cfg(target_os = "none")]
        let pointer = minik_user::memory::reserve(pages, minik_user::VM_READ | minik_user::VM_WRITE)
            .map_err(Error::System)? as *mut u8;
        #[cfg(not(target_os = "none"))]
        let pointer = {
            extern crate std;
            unsafe {
                std::alloc::alloc_zeroed(
                    std::alloc::Layout::from_size_align(pages * 4096, 4096).unwrap(),
                )
            }
        };
        Ok(Self {
            pointer: NonNull::new(pointer).ok_or(Error::Allocation)?,
            pages,
        })
    }
    fn at(&self, offset: usize) -> *mut u8 {
        unsafe { self.pointer.as_ptr().add(offset) }
    }
}
impl Drop for Memory {
    fn drop(&mut self) {
        #[cfg(target_os = "none")]
        if let Err(error) = minik_user::memory::unmap(self.pointer.as_ptr() as u64, self.pages) {
            minik_user::eprintln!("modern memory unmap: {error}");
        }
        #[cfg(not(target_os = "none"))]
        {
            extern crate std;
            unsafe {
                std::alloc::dealloc(
                    self.pointer.as_ptr(),
                    std::alloc::Layout::from_size_align(self.pages * 4096, 4096).unwrap(),
                );
            }
        }
    }
}
#[derive(Clone, Copy, Debug, Default)]
pub struct Info {
    pub width: u32,
    pub height: u32,
    pub duration_ns: u64,
    pub arena_peak: usize,
    pub video_frames: u64,
    pub audio_frames: u64,
    pub c_stack_bytes: usize,
    pub reserved_pages: usize,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Video { timestamp_ns: u64 },
    Audio { timestamp_ns: u64, samples: usize },
    End,
}
pub struct Decoder {
    memory: Memory,
    handle: NonNull<c_void>,
    info: Info,
    last: Event,
    failed: bool,
}
impl Decoder {
    pub fn open_bytes(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.is_empty() || bytes.len() > INPUT_LIMIT {
            return Err(Error::Limit);
        }
        let _guard = Guard::enter()?;
        let header = unsafe { minik_modern_header_size() };
        if header > 512 * 1024 {
            return Err(Error::Limit);
        }
        let memory = Memory::new(INPUT_LIMIT + header + ARENA)?;
        unsafe {
            core::ptr::copy_nonoverlapping(bytes.as_ptr(), memory.at(0), bytes.len());
        }
        let mut error = 0;
        let pointer = unsafe {
            minik_modern_open(
                memory.at(INPUT_LIMIT),
                header + ARENA,
                memory.at(0),
                bytes.len(),
                &mut error,
            )
        };
        let Some(handle) = NonNull::new(pointer) else {
            unsafe {
                minik_modern_close(memory.at(INPUT_LIMIT).cast());
            }
            return Err(Error::Decoder(error));
        };
        let mut decoder = Self {
            memory,
            handle,
            info: Info::default(),
            last: Event::End,
            failed: false,
        };
        decoder.refresh();
        Ok(decoder)
    }
    fn refresh(&mut self) {
        let mut values = [0; 7];
        unsafe {
            minik_modern_info(self.handle.as_ptr(), values.as_mut_ptr());
        }
        self.info = Info {
            width: values[0] as u32,
            height: values[1] as u32,
            duration_ns: values[2],
            arena_peak: values[3] as usize,
            video_frames: values[4],
            audio_frames: values[5],
            c_stack_bytes: values[6] as usize,
            reserved_pages: self.memory.pages,
        };
    }
    pub fn info(&self) -> Info {
        self.info
    }
    pub fn next_event(&mut self) -> Result<Event, Error> {
        if self.failed {
            return Err(Error::Decode);
        }
        let _guard = Guard::enter()?;
        let (mut pts, mut samples) = (0, 0);
        self.last = Event::End;
        let result = unsafe { minik_modern_next(self.handle.as_ptr(), &mut pts, &mut samples) };
        self.refresh();
        self.last = match result {
            0 => Event::End,
            1 => Event::Video { timestamp_ns: pts },
            2 if samples <= 11520 => Event::Audio {
                timestamp_ns: pts,
                samples,
            },
            other => {
                self.failed = true;
                return Err(Error::Decoder(other));
            }
        };
        Ok(self.last)
    }
    pub fn frame(&self) -> Option<Frame<'_>> {
        if !matches!(self.last, Event::Video { .. }) {
            return None;
        }
        let width = self.info.width;
        Some(Frame {
            rgb: unsafe {
                core::slice::from_raw_parts(
                    minik_modern_rgb(self.handle.as_ptr()),
                    width as usize * self.info.height as usize * 3,
                )
            },
            width,
            height: self.info.height,
            stride: width as usize * 3,
        })
    }
    pub fn pcm(&self) -> &[i16] {
        let Event::Audio { samples, .. } = self.last else {
            return &[];
        };
        unsafe { core::slice::from_raw_parts(minik_modern_pcm(self.handle.as_ptr()), samples) }
    }
}
impl Drop for Decoder {
    fn drop(&mut self) {
        // All library calls are serialized; a competing call cannot outlive &mut self.
        // Different decoders may live independently, but cannot call C concurrently.
        while LOCK
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            core::hint::spin_loop();
        }
        unsafe {
            minik_modern_close(self.handle.as_ptr());
        }
        LOCK.store(false, Ordering::Release);
    }
}

#[cfg(target_os = "none")]
pub mod native {
    use super::*;
    use crate::media::State;
    use minik_user as os;
    const FRAME_SLOTS: usize = 4;
    pub struct Player {
        decoder: Option<Decoder>,
        output: Option<os::audio::Output>,
        frames: Memory,
        info: Info,
        state: State,
        pending: Option<Event>,
        audio_offset: usize,
        frame_times: [u64; FRAME_SLOTS],
        queued_video: usize,
        displayed: bool,
        front: usize,
        position: u64,
        last_clock: u64,
        ended: bool,
        presented: u64,
        maximum_decode_ms: u64,
    }
    impl Player {
        pub fn open_bytes(bytes: &[u8]) -> Result<Self, Error> {
            let decoder = Decoder::open_bytes(bytes)?;
            Self::from_decoder(decoder)
        }
        pub fn from_decoder(decoder: Decoder) -> Result<Self, Error> {
            let info = decoder.info();
            Ok(Self {
                decoder: Some(decoder),
                output: None,
                frames: Memory::new(RGB_LIMIT * FRAME_SLOTS)?,
                info,
                state: State::Paused,
                pending: None,
                audio_offset: 0,
                frame_times: [0; FRAME_SLOTS],
                queued_video: 0,
                displayed: false,
                front: 0,
                position: 0,
                last_clock: 0,
                ended: false,
                presented: 0,
                maximum_decode_ms: 0,
            })
        }
        pub fn enable_audio(&mut self) -> Result<(), Error> {
            if self.decoder.is_none() || matches!(self.state, State::Error | State::Ended) {
                return Err(Error::Decode);
            }
            if self.output.is_some() {
                return Ok(());
            }
            self.output = Some(os::audio::Output::open().map_err(Error::System)?);
            Ok(())
        }
        pub fn state(&self) -> State {
            self.state
        }
        pub fn position_ms(&self) -> u64 {
            self.position / 1_000_000
        }
        pub fn info(&self) -> Info {
            self.decoder.as_ref().map_or(self.info, Decoder::info)
        }
        pub fn presented(&self) -> u64 {
            self.presented
        }
        pub fn maximum_decode_ms(&self) -> u64 {
            self.maximum_decode_ms
        }
        pub fn status(&self) -> Result<os::AudioStatus, Error> {
            self.output
                .as_ref()
                .ok_or(Error::Decode)?
                .status()
                .map_err(Error::System)
        }
        pub fn frame(&self) -> Option<Frame<'_>> {
            if !self.displayed {
                return None;
            }
            Some(Frame {
                rgb: unsafe {
                    core::slice::from_raw_parts(
                        self.frames.at(self.front * RGB_LIMIT),
                        self.info.width as usize * self.info.height as usize * 3,
                    )
                },
                width: self.info.width,
                height: self.info.height,
                stride: self.info.width as usize * 3,
            })
        }
        fn clock(&mut self, now: u64) -> Result<(), Error> {
            if now < self.last_clock {
                return Err(Error::Clock);
            }
            let elapsed = now - self.last_clock;
            self.last_clock = now;
            let status = self.status()?;
            let audio = status.played_frames * 1_000_000_000 / 48000;
            self.position = if status.queued_frames == 0 && self.state == State::Playing {
                // A video tail can outlive the audio track; do not freeze at the last PCM sample.
                audio.max(
                    self.position
                        .saturating_add(elapsed.saturating_mul(1_000_000)),
                )
            } else {
                audio.max(self.position)
            };
            Ok(())
        }
        pub fn play(&mut self, now: u64) -> Result<(), Error> {
            if self.decoder.is_none() || matches!(self.state, State::Error | State::Ended) {
                return Err(Error::Decode);
            }
            let result = (|| {
                self.enable_audio()?;
                self.clock(now)?;
                self.state = State::Playing;
                self.tick(now).map(|_| ())
            })();
            if result.is_err() {
                self.state = State::Error;
                drop(self.output.take());
            }
            result
        }
        pub fn pause(&mut self, now: u64) -> Result<(), Error> {
            if !matches!(self.state, State::Playing | State::Paused) || self.decoder.is_none() {
                return Err(Error::Decode);
            }
            let result = (|| {
                self.output
                    .as_ref()
                    .ok_or(Error::Decode)?
                    .control(os::AUDIO_PAUSE, 0)
                    .map_err(Error::System)?;
                self.clock(now)?;
                self.state = State::Paused;
                Ok(())
            })();
            if result.is_err() {
                self.state = State::Error;
                drop(self.output.take());
            }
            result
        }
        pub fn cancel(&mut self) {
            drop(self.output.take());
            if let Some(decoder) = self.decoder.take() {
                self.info = decoder.info();
                drop(decoder);
            }
            self.pending = None;
            self.queued_video = 0;
            self.displayed = false;
            self.state = State::Paused;
            self.ended = true;
        }
        pub fn tick(&mut self, now: u64) -> Result<bool, Error> {
            if self.state != State::Playing {
                return Ok(false);
            }
            let result = self.pump(now);
            if result.is_err() {
                self.state = State::Error;
                drop(self.output.take());
            }
            result
        }
        fn pump(&mut self, now: u64) -> Result<bool, Error> {
            self.clock(now)?;
            let mut changed = false;
            let next = (self.front + 1) % FRAME_SLOTS;
            if self.queued_video > 0 && self.frame_times[next] <= self.position {
                self.front = next;
                self.displayed = true;
                self.queued_video -= 1;
                self.presented += 1;
                changed = true;
            }
            let output = self.output.as_ref().ok_or(Error::Decode)?;
            for _ in 0..16 {
                if self.pending.is_none() && !self.ended {
                    if output.status().map_err(Error::System)?.queued_frames >= 9600 {
                        break;
                    }
                    let start = os::monotonic_ms().map_err(Error::System)?;
                    self.pending = Some(self.decoder.as_mut().ok_or(Error::Decode)?.next_event()?);
                    let elapsed = os::monotonic_ms()
                        .map_err(Error::System)?
                        .saturating_sub(start);
                    self.maximum_decode_ms = self.maximum_decode_ms.max(elapsed);
                }
                match self.pending {
                    Some(Event::Video { timestamp_ns }) => {
                        if self.queued_video + 1 == FRAME_SLOTS {
                            break;
                        }
                        let slot = (self.front + self.queued_video + 1) % FRAME_SLOTS;
                        let frame = self
                            .decoder
                            .as_ref()
                            .ok_or(Error::Decode)?
                            .frame()
                            .ok_or(Error::Decode)?;
                        unsafe {
                            core::ptr::copy_nonoverlapping(
                                frame.rgb.as_ptr(),
                                self.frames.at(slot * RGB_LIMIT),
                                frame.rgb.len(),
                            );
                        }
                        self.frame_times[slot] = timestamp_ns;
                        self.queued_video += 1;
                        self.pending = None;
                    }
                    Some(Event::Audio { .. }) => {
                        let pcm = self.decoder.as_ref().ok_or(Error::Decode)?.pcm();
                        match output.write(&pcm[self.audio_offset..]) {
                            Ok(count) if count <= pcm.len() - self.audio_offset => {
                                self.audio_offset += count
                            }
                            Ok(_) => return Err(Error::Decode),
                            Err(os::WOULD_BLOCK) => break,
                            Err(error) => return Err(Error::System(error)),
                        }
                        if self.audio_offset == pcm.len() {
                            self.audio_offset = 0;
                            self.pending = None;
                        } else {
                            break;
                        }
                    }
                    Some(Event::End) => {
                        self.ended = true;
                        self.pending = None;
                        output.control(os::AUDIO_DRAIN, 0).map_err(Error::System)?;
                        break;
                    }
                    None => break,
                }
            }
            let status = output.status().map_err(Error::System)?;
            if status.queued_frames > 0 && status.flags & os::AUDIO_RUNNING == 0 {
                match output.control(os::AUDIO_PLAY, 0) {
                    Ok(()) | Err(os::WOULD_BLOCK) => {}
                    Err(error) => return Err(Error::System(error)),
                }
            }
            if self.ended && self.queued_video == 0 && status.queued_frames == 0 {
                self.state = State::Ended;
            }
            Ok(changed)
        }
    }
    impl Drop for Player {
        fn drop(&mut self) {
            self.cancel();
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());
    #[test]
    fn bounded_and_malformed_inputs() {
        let _serial = SERIAL.lock().unwrap();
        assert!(Decoder::open_bytes(&[]).is_err());
        assert!(Decoder::open_bytes(b"not WebM").is_err());
        assert!(Decoder::open_bytes(&std::vec![0;INPUT_LIMIT+1]).is_err());
    }
    #[test]
    #[ignore = "requires the pinned public Chromium Bear fixture"]
    fn public_profile_fixture_decodes_to_end() {
        let _serial = SERIAL.lock().unwrap();
        let input = std::fs::read(std::env::var("MINIK_MODERN_PUBLIC_FIXTURE").unwrap()).unwrap();
        let mut decoder = Decoder::open_bytes(&input).unwrap();
        assert_eq!((decoder.info().width, decoder.info().height), (320, 240));
        let (mut video, mut audio) = (0, 0);
        for _ in 0..300 {
            match decoder.next_event().unwrap() {
                Event::Video { .. } => {
                    video += 1;
                    assert_eq!(decoder.frame().unwrap().rgb.len(), 320 * 240 * 3);
                }
                Event::Audio { .. } => audio += decoder.pcm().len() / 2,
                Event::End => {
                    assert_eq!((video, audio), (82, 130048));
                    std::println!("public fixture decoded videos={video} audio_frames={audio} info={:?}", decoder.info());
                    return;
                }
            }
        }
        panic!("public fixture exceeded bounded event count");
    }
    #[test]
    #[ignore = "requires original generated fixture and independent FFmpeg references"]
    fn generated_full_av_reference() {
        use std::{fs, path::PathBuf};
        let _serial = SERIAL.lock().unwrap();
        let root = PathBuf::from(std::env::var("MINIK_MODERN_FIXTURE").unwrap());
        let input = fs::read(root.join("modern.webm")).unwrap();
        let mut decoder = Decoder::open_bytes(&input).unwrap();
        let mut rgb = std::vec::Vec::new();
        let mut pcm = std::vec::Vec::new();
        let (mut videos, mut audio) = (0, 0);
        loop {
            match decoder.next_event().unwrap() {
                Event::Video { .. } => {
                    videos += 1;
                    rgb.extend_from_slice(decoder.frame().unwrap().rgb);
                }
                Event::Audio { .. } => {
                    audio += 1;
                    pcm.extend_from_slice(decoder.pcm());
                }
                Event::End => break,
            }
        }
        assert!(videos > 30 && audio > 50);
        let reference_rgb = fs::read(root.join("reference.rgb")).unwrap();
        assert_eq!(rgb.len(), reference_rgb.len());
        let mean = rgb
            .iter()
            .zip(&reference_rgb)
            .map(|(&a, &b)| a.abs_diff(b) as u64)
            .sum::<u64>() as f64
            / rgb.len() as f64;
        assert!(mean < 2.0, "RGB mean absolute error {mean}");
        let reference_pcm = fs::read(root.join("reference.pcm")).unwrap();
        let reference: std::vec::Vec<i16> = reference_pcm
            .chunks_exact(2)
            .map(|p| i16::from_le_bytes([p[0], p[1]]))
            .collect();
        assert_eq!(pcm.len(), reference.len());
        let error = pcm
            .iter()
            .zip(&reference)
            .map(|(&a, &b)| (a as f64 - b as f64).powi(2))
            .sum::<f64>();
        let energy = reference.iter().map(|&s| (s as f64).powi(2)).sum::<f64>();
        let rms = (error / energy).sqrt();
        assert!(rms < 0.03, "PCM relative RMS {rms}");
        std::println!("modern reference RGB_MAE={mean} PCM_RMS={rms} videos={videos} packets={audio} info={:?}",decoder.info());
        drop(decoder);
        for marker in [b"V_VP9".as_slice(), b"A_OPUS".as_slice()] {
            let mut unsupported = input.clone();
            let start = unsupported
                .windows(marker.len())
                .position(|p| p == marker)
                .unwrap();
            unsupported[start + marker.len() - 1] = b'?';
            assert!(Decoder::open_bytes(&unsupported).is_err());
        }
        for cut in [input.len() / 4, input.len() / 2, input.len() - 100] {
            assert!(Decoder::open_bytes(&input[..cut]).is_err());
        }
        let color = fs::read(root.join("unsupported-color.webm")).unwrap();
        assert!(Decoder::open_bytes(&color).is_err());
        let gap = fs::read(root.join("unsupported-gap.webm")).unwrap();
        let mut decoder = Decoder::open_bytes(&gap).unwrap();
        loop {
            match decoder.next_event() {
                Err(Error::Decoder(-3)) => break,
                Ok(Event::Video { .. }) => {}
                other => panic!("expected unsupported initial audio gap, got {other:?}"),
            }
        }
        assert!(decoder.frame().is_none() && decoder.pcm().is_empty());
        assert!(decoder.next_event().is_err());
    }
}
