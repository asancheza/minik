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
#[cfg(test)]
static MAPPED_PAGES: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);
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
        let pointer = NonNull::new(pointer).ok_or(Error::Allocation)?;
        #[cfg(test)]
        MAPPED_PAGES.fetch_add(pages, Ordering::Relaxed);
        Ok(Self { pointer, pages })
    }
    fn at(&self, offset: usize) -> *mut u8 {
        unsafe { self.pointer.as_ptr().add(offset) }
    }
}
impl Drop for Memory {
    fn drop(&mut self) {
        #[cfg(test)]
        MAPPED_PAGES.fetch_sub(self.pages, Ordering::Relaxed);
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
    pub total_audio_packets: u64,
    pub audio_packets: u64,
    pub total_packets: u64,
    pub c_stack_bytes: usize,
    pub reserved_pages: usize,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Video { timestamp_ns: u64 },
    Audio { timestamp_ns: u64, samples: usize },
    End,
}
#[cfg(any(target_os = "none", test))]
const FRAME_SLOTS: usize = 4;

#[cfg(any(target_os = "none", test))]
#[derive(Default)]
struct FrameQueue {
    times: [u64; FRAME_SLOTS],
    front: usize,
    len: usize,
    displayed: bool,
}
#[cfg(any(target_os = "none", test))]
impl FrameQueue {
    fn full(&self) -> bool {
        self.len == FRAME_SLOTS - 1
    }
    fn push(&mut self, timestamp: u64) -> Option<usize> {
        if self.full() {
            return None;
        }
        let slot = (self.front + self.len + 1) % FRAME_SLOTS;
        self.times[slot] = timestamp;
        self.len += 1;
        Some(slot)
    }
    fn select_due(&mut self, position: u64) -> u64 {
        let mut retired = 0;
        for _ in 0..FRAME_SLOTS - 1 {
            let next = (self.front + 1) % FRAME_SLOTS;
            if self.len == 0 || self.times[next] > position {
                break;
            }
            self.front = next;
            self.len -= 1;
            self.displayed = true;
            retired += 1;
        }
        retired
    }
    fn clear(&mut self) {
        *self = Self::default();
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SelectionStats {
    pub selected: u64,
    pub dropped: u64,
    pub ring_blocks: u64,
    pub maximum_decode_ms: u64,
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
        let mut values = [0; 10];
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
            total_audio_packets: values[7],
            audio_packets: values[8],
            total_packets: values[9],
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

#[cfg(any(target_os = "none", test))]
pub mod native {
    #[cfg(all(test, not(target_os = "none")))]
    use super::tests::os;
    use super::*;
    use crate::media::State;
    #[cfg(target_os = "none")]
    use minik_user as os;
    pub struct Player {
        decoder: Option<Decoder>,
        output: Option<os::audio::Output>,
        frames: Memory,
        info: Info,
        state: State,
        pending: Option<Event>,
        audio_offset: usize,
        video: FrameQueue,
        position: u64,
        last_clock: u64,
        ended: bool,
        audio_draining: bool,
        stats: SelectionStats,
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
                video: FrameQueue::default(),
                position: 0,
                last_clock: 0,
                ended: false,
                audio_draining: false,
                stats: SelectionStats::default(),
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
        pub fn selection_stats(&self) -> SelectionStats {
            self.stats
        }
        #[cfg(test)]
        pub(super) fn frame_timing(&self) -> Option<(u64, u64)> {
            self.video
                .displayed
                .then(|| (self.video.times[self.video.front], self.position))
        }
        #[cfg(test)]
        pub(super) fn queued_timing(&self) -> (usize, u64) {
            (
                self.video.len,
                self.video.times[(self.video.front + 1) % FRAME_SLOTS],
            )
        }
        pub fn maximum_decode_ms(&self) -> u64 {
            self.stats.maximum_decode_ms
        }
        pub fn status(&self) -> Result<os::AudioStatus, Error> {
            self.output
                .as_ref()
                .ok_or(Error::Decode)?
                .status()
                .map_err(Error::System)
        }
        pub fn frame(&self) -> Option<Frame<'_>> {
            if !self.video.displayed {
                return None;
            }
            Some(Frame {
                rgb: unsafe {
                    core::slice::from_raw_parts(
                        self.frames.at(self.video.front * RGB_LIMIT),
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
            self.position = if self.audio_draining
                && status.flags & os::AUDIO_DRAINED != 0
                && self.state == State::Playing
            {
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
            self.video.clear();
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
            let mut retired = self.video.select_due(self.position);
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
                    self.stats.maximum_decode_ms = self.stats.maximum_decode_ms.max(elapsed);
                }
                match self.pending {
                    Some(Event::Video { timestamp_ns }) => {
                        if self.video.full() {
                            self.stats.ring_blocks += 1;
                            break;
                        }
                        let frame = self
                            .decoder
                            .as_ref()
                            .ok_or(Error::Decode)?
                            .frame()
                            .ok_or(Error::Decode)?;
                        let slot = self.video.push(timestamp_ns).expect("capacity checked");
                        unsafe {
                            core::ptr::copy_nonoverlapping(
                                frame.rgb.as_ptr(),
                                self.frames.at(slot * RGB_LIMIT),
                                frame.rgb.len(),
                            );
                        }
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
                        break;
                    }
                    None => break,
                }
            }
            let info = self.decoder.as_ref().ok_or(Error::Decode)?.info();
            let audio_complete = info.total_audio_packets != 0
                && info.audio_packets == info.total_audio_packets
                && !matches!(self.pending, Some(Event::Audio { .. }));
            if audio_complete && !self.audio_draining {
                output.control(os::AUDIO_DRAIN, 0).map_err(Error::System)?;
                self.audio_draining = true;
            }
            let status = output.status().map_err(Error::System)?;
            // PCM may have drained during decode; retire newly due frames first.
            self.position = self
                .position
                .max(status.played_frames * 1_000_000_000 / 48000);
            retired += self.video.select_due(self.position);
            if retired != 0 {
                self.stats.selected += 1;
                self.stats.dropped += retired - 1;
            }
            if !audio_complete
                && matches!(self.pending, Some(Event::Video { .. }))
                && self.video.full()
                && status.queued_frames == 0
                && self.video.times[(self.video.front + 1) % FRAME_SLOTS] > self.position
            {
                return Err(Error::UnsupportedInterleave);
            }
            if status.queued_frames > 0 && status.flags & os::AUDIO_RUNNING == 0 {
                match output.control(os::AUDIO_PLAY, 0) {
                    Ok(()) | Err(os::WOULD_BLOCK) => {}
                    Err(error) => return Err(Error::System(error)),
                }
            }
            if self.ended && self.video.len == 0 && status.queued_frames == 0 {
                self.state = State::Ended;
            }
            Ok(retired != 0)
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
    // Test only the hardware boundary; run the production Player and C decoder.
    pub mod os {
        use super::std;
        use std::{cell::RefCell, rc::Rc, vec::Vec};
        pub const AUDIO_PLAY: u64 = 1;
        pub const AUDIO_PAUSE: u64 = 2;
        pub const AUDIO_DRAIN: u64 = 4;
        pub const AUDIO_RUNNING: u64 = 1;
        pub const AUDIO_DRAINED: u64 = 4;
        pub const WOULD_BLOCK: i64 = -11;
        #[derive(Default, Debug)]
        pub struct AudioStatus {
            pub played_frames: u64,
            pub queued_frames: u64,
            pub flags: u64,
        }
        #[derive(Default)]
        pub struct Sink {
            pub pcm: Vec<i16>,
            pub played: u64,
            pub queued: u64,
            pub running: bool,
            pub draining: bool,
            pub drain_calls: usize,
            pub block_writes: usize,
            pub max_write: usize,
            pub open: bool,
            pub closes: usize,
            pub drain_after_decode: bool,
            pub clock_calls: usize,
            pub decode_drains: usize,
            pub queued_at_drain: Option<u64>,
        }
        impl Sink {
            pub fn advance(&mut self, frames: u64) {
                if self.running {
                    let count = frames.min(self.queued);
                    self.queued -= count;
                    self.played += count;
                }
            }
        }
        std::thread_local! {
            static SINK: RefCell<Rc<RefCell<Sink>>> = RefCell::new(Rc::new(RefCell::new(Sink::default())));
        }
        pub fn setup() -> Rc<RefCell<Sink>> {
            let sink = Rc::new(RefCell::new(Sink {
                max_write: usize::MAX,
                ..Sink::default()
            }));
            SINK.with(|current| *current.borrow_mut() = sink.clone());
            sink
        }
        pub fn monotonic_ms() -> Result<u64, i64> {
            SINK.with(|current| {
                let sink = current.borrow().clone();
                let mut sink = sink.borrow_mut();
                sink.clock_calls += 1;
                if sink.drain_after_decode && sink.clock_calls % 2 == 0 {
                    let queued = sink.queued;
                    let played = sink.played;
                    sink.advance(queued);
                    if sink.played != played {
                        sink.decode_drains += 1;
                    }
                }
            });
            Ok(0)
        }
        pub mod audio {
            use super::*;
            pub struct Output(Rc<RefCell<Sink>>);
            impl Output {
                pub fn open() -> Result<Self, i64> {
                    let sink = SINK.with(|current| current.borrow().clone());
                    assert!(!sink.borrow().open, "one output lease");
                    sink.borrow_mut().open = true;
                    Ok(Self(sink))
                }
                pub fn write(&self, pcm: &[i16]) -> Result<usize, i64> {
                    let mut sink = self.0.borrow_mut();
                    assert!(!sink.draining, "PCM write after audio EOS");
                    if sink.block_writes != 0 {
                        sink.block_writes -= 1;
                        return Err(WOULD_BLOCK);
                    }
                    let count = pcm
                        .len()
                        .min(sink.max_write)
                        .min((9600 - sink.queued.min(9600)) as usize * 2);
                    if count == 0 {
                        return Err(WOULD_BLOCK);
                    }
                    assert_eq!(count % 2, 0);
                    sink.pcm.extend_from_slice(&pcm[..count]);
                    sink.queued += count as u64 / 2;
                    Ok(count)
                }
                pub fn status(&self) -> Result<AudioStatus, i64> {
                    let sink = self.0.borrow();
                    Ok(AudioStatus {
                        played_frames: sink.played,
                        queued_frames: sink.queued,
                        flags: if sink.running { AUDIO_RUNNING } else { 0 }
                            | if sink.draining && sink.queued == 0 {
                                AUDIO_DRAINED
                            } else {
                                0
                            },
                    })
                }
                pub fn control(&self, operation: u64, _: u64) -> Result<(), i64> {
                    let mut sink = self.0.borrow_mut();
                    match operation {
                        AUDIO_PLAY => {
                            if sink.queued == 0 {
                                return Err(WOULD_BLOCK);
                            }
                            sink.running = true;
                        }
                        AUDIO_PAUSE => sink.running = false,
                        AUDIO_DRAIN => {
                            assert!(!sink.draining);
                            sink.queued_at_drain = Some(sink.queued);
                            sink.draining = true;
                            sink.drain_calls += 1;
                        }
                        _ => panic!("unexpected audio operation"),
                    }
                    Ok(())
                }
            }
            impl Drop for Output {
                fn drop(&mut self) {
                    let mut sink = self.0.borrow_mut();
                    assert!(sink.open);
                    sink.open = false;
                    sink.running = false;
                    sink.queued = 0;
                    sink.draining = false;
                    sink.closes += 1;
                }
            }
        }
    }
    #[test]
    fn retained_due_frames_are_coalesced_without_crossing_a_future_frame() {
        let mut queue = FrameQueue::default();
        assert_eq!(queue.select_due(u64::MAX), 0);
        for timestamp in [10, 20, 40] {
            assert!(queue.push(timestamp).is_some());
        }
        assert!(queue.push(50).is_none());
        assert_eq!(queue.select_due(9), 0);
        assert_eq!(queue.select_due(30), 2);
        assert_eq!(queue.times[queue.front], 20);
        assert_eq!(queue.len, 1);
        for timestamp in [50, 60] {
            assert!(queue.push(timestamp).is_some());
        }
        assert_eq!(queue.select_due(60), 3);
        assert_eq!(queue.times[queue.front], 60);
        assert_eq!(queue.len, 0);
        for timestamp in [100, 110, 120] {
            queue.push(timestamp).unwrap();
        }
        assert_eq!(queue.select_due(99), 0);
        assert_eq!(queue.select_due(u64::MAX), FRAME_SLOTS as u64 - 1);
        queue.clear();
        assert!(!queue.displayed && queue.len == 0);
    }
    fn elements(mut input: &[u8]) -> std::vec::Vec<(u32, &[u8])> {
        let mut result = std::vec::Vec::new();
        while !input.is_empty() {
            let id_len = input[0].leading_zeros() as usize + 1;
            assert!(id_len <= 4 && input.len() > id_len);
            let id = input[..id_len]
                .iter()
                .fold(0u32, |n, &b| (n << 8) | b as u32);
            input = &input[id_len..];
            let size_len = input[0].leading_zeros() as usize + 1;
            assert!(size_len <= 8 && input.len() >= size_len);
            let size = input[..size_len]
                .iter()
                .enumerate()
                .fold(0u64, |n, (i, &b)| {
                    (n << 8)
                        | if i == 0 {
                            b as u64 & (0xffu64 >> size_len)
                        } else {
                            b as u64
                        }
                }) as usize;
            input = &input[size_len..];
            assert!(size <= input.len());
            result.push((id, &input[..size]));
            input = &input[size..];
        }
        result
    }
    fn element(id: u32, body: &[u8]) -> std::vec::Vec<u8> {
        let mut result = std::vec::Vec::new();
        let bytes = id.to_be_bytes();
        result.extend_from_slice(&bytes[bytes.iter().position(|&b| b != 0).unwrap()..]);
        let width = (1..=8)
            .find(|&n| (body.len() as u64) < (1u64 << (7 * n)) - 1)
            .unwrap();
        let size = (body.len() as u64 | (1u64 << (7 * width))).to_be_bytes();
        result.extend_from_slice(&size[8 - width..]);
        result.extend_from_slice(body);
        result
    }
    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Variant {
        AudioLonger,
        Preskip,
        LastZero,
        TruncatedGroup,
        UnknownCluster,
        EarlyVideo,
        LateLastAudio,
        PlayableLateAudio,
    }
    // Surgery is confined to the project's original CC0 fixture, in test memory;
    // compressed packets are not transcoded and no playback path rewrites files.
    fn variant(
        input: &[u8],
        mode: Variant,
        cluster: i64,
        changes: &mut usize,
    ) -> std::vec::Vec<u8> {
        let mut result = std::vec::Vec::new();
        for (id, body) in elements(input) {
            let mut output = body.to_vec();
            if matches!(id, 0x18538067 | 0x1654ae6b | 0xae | 0x1f43b675 | 0xa0) {
                let base = if id == 0x1f43b675 {
                    elements(body)
                        .iter()
                        .find(|e| e.0 == 0xe7)
                        .map(|e| e.1.iter().fold(0i64, |n, &b| (n << 8) | b as i64))
                        .unwrap()
                } else {
                    cluster
                };
                output = variant(body, mode, base, changes);
                if mode == Variant::TruncatedGroup && id == 0xa0 {
                    output.push(0xa1);
                    *changes += 1;
                }
            } else if matches!(id, 0x114d9b74 | 0x1c53bb6b) {
                continue;
            } else if mode == Variant::AudioLonger && id == 0xa3 && body[0] == 0x81 {
                let time = cluster + i16::from_be_bytes([body[1], body[2]]) as i64;
                if time >= 2000 {
                    *changes += 1;
                    continue;
                }
            } else if mode == Variant::Preskip && id == 0x63a2 && body.starts_with(b"OpusHead") {
                output[10..12].copy_from_slice(&1920u16.to_le_bytes());
                *changes += 1;
            } else if mode == Variant::Preskip && id == 0x56aa {
                output = 40_000_000u32.to_be_bytes().to_vec();
                *changes += 1;
            } else if mode == Variant::LastZero && id == 0x75a2 {
                output = 20_000_000u32.to_be_bytes().to_vec();
                *changes += 1;
            }
            if id == 0x1f43b675
                && matches!(
                    mode,
                    Variant::EarlyVideo | Variant::LateLastAudio | Variant::PlayableLateAudio
                )
            {
                let children = elements(&output);
                let track = |id, body: &[u8]| {
                    if id == 0xa3 {
                        Some(body[0] & 0x7f)
                    } else if id == 0xa0 {
                        elements(body)
                            .iter()
                            .find(|e| e.0 == 0xa1)
                            .map(|e| e.1[0] & 0x7f)
                    } else {
                        None
                    }
                };
                let moved: std::vec::Vec<usize> = if mode == Variant::EarlyVideo {
                    children
                        .iter()
                        .enumerate()
                        .filter(|(_, (id, body))| {
                            track(*id, body) == Some(1)
                                && children
                                    .iter()
                                    .any(|(id, body)| *id == 0xe7 && body.iter().all(|&b| b == 0))
                        })
                        .take(6)
                        .map(|(i, _)| i)
                        .collect()
                } else {
                    children
                        .iter()
                        .enumerate()
                        .filter(|(_, (id, body))| {
                            *id == 0xa0
                                && track(*id, body) == Some(2)
                                && elements(body).iter().any(|(id, _)| *id == 0x75a2)
                        })
                        .map(|(i, _)| i)
                        .collect()
                };
                let mut reordered = std::vec::Vec::new();
                if mode == Variant::EarlyVideo {
                    for &(id, body) in &children {
                        if track(id, body).is_none() {
                            reordered.extend(element(id, body));
                        }
                    }
                    for &index in &moved {
                        let (id, body) = children[index];
                        reordered.extend(element(id, body));
                    }
                }
                let mut videos = 0;
                for (i, &(id, body)) in children.iter().enumerate() {
                    if !moved.contains(&i)
                        && (mode != Variant::EarlyVideo || track(id, body).is_some())
                    {
                        reordered.extend(element(id, body));
                        if mode == Variant::PlayableLateAudio && track(id, body) == Some(1) {
                            videos += 1;
                            if videos == 2 {
                                for &index in &moved {
                                    let (id, body) = children[index];
                                    reordered.extend(element(id, body));
                                }
                            }
                        }
                    }
                }
                if mode == Variant::PlayableLateAudio && !moved.is_empty() {
                    assert!(videos >= 2);
                }
                if mode == Variant::LateLastAudio {
                    for &index in &moved {
                        let (id, body) = children[index];
                        reordered.extend(element(id, body));
                    }
                }
                *changes += moved.len();
                output = reordered;
            }
            if mode == Variant::UnknownCluster && id == 0x1f43b675 {
                result.extend_from_slice(&id.to_be_bytes());
                result.push(0xff);
                result.extend(output);
                *changes += 1;
                continue;
            }
            result.extend(element(id, &output));
        }
        result
    }
    fn decoded_pcm(input: &[u8]) -> (std::vec::Vec<i16>, Info, usize) {
        let mut decoder = Decoder::open_bytes(input).unwrap();
        assert!(decoder.info().total_audio_packets > 0);
        assert_eq!(decoder.info().audio_packets, 0);
        let mut pcm = std::vec::Vec::new();
        let mut events = 0;
        for _ in 0..10000 {
            match decoder.next_event().unwrap() {
                Event::Video { .. } => {}
                Event::Audio { .. } => {
                    events += 1;
                    pcm.extend_from_slice(decoder.pcm());
                }
                Event::End => {
                    assert_eq!(
                        decoder.info().audio_packets,
                        decoder.info().total_audio_packets
                    );
                    return (pcm, decoder.info(), events);
                }
            }
        }
        panic!("bounded decoder did not reach EOF");
    }
    fn track_blocks(input: &[u8], track: u8, output: &mut std::vec::Vec<std::vec::Vec<u8>>) {
        for (id, body) in elements(input) {
            if matches!(id, 0x18538067 | 0x1f43b675 | 0xa0) {
                track_blocks(body, track, output);
            } else if matches!(id, 0xa3 | 0xa1) && body[0] & 0x7f == track {
                output.push(body.to_vec());
            }
        }
    }
    #[test]
    #[ignore = "requires original CC0 fixtures; explicit restricted playback profile"]
    fn accepted_but_unplayable_mux_returns_visible_typed_interleave_error() {
        use crate::media::State;
        let _serial = SERIAL.lock().unwrap();
        let baseline = MAPPED_PAGES.load(Ordering::Relaxed);
        let root = std::path::PathBuf::from(std::env::var("MINIK_MODERN_FIXTURE").unwrap());
        let out = std::path::PathBuf::from(std::env::var("MINIK_MUX_REPRO_OUT").unwrap());
        std::fs::create_dir_all(&out).unwrap();
        let original = std::fs::read(root.join("modern.webm")).unwrap();
        let tail = std::fs::read(root.join("video-tail.webm")).unwrap();
        let mut changes = 0;
        let last_zero = variant(&tail, Variant::LastZero, 0, &mut changes);
        assert_eq!(changes, 1);
        for (name, base, mode, expected_pcm) in [
            ("early-video", original, Variant::EarlyVideo, 192000),
            ("late-zero-audio", last_zero, Variant::LateLastAudio, 95688),
        ] {
            let mut changes = 0;
            let input = variant(&base, mode, 0, &mut changes);
            assert_eq!(changes, if mode == Variant::EarlyVideo { 6 } else { 1 });
            for track in [1, 2] {
                let (mut before, mut after) = (std::vec::Vec::new(), std::vec::Vec::new());
                track_blocks(&base, track, &mut before);
                track_blocks(&input, track, &mut after);
                assert!(!before.is_empty());
                assert_eq!(
                    before, after,
                    "packet payload/relative PTS/per-track order changed"
                );
            }
            let (expected, info, audio_events) = decoded_pcm(&input);
            assert_eq!(expected.len() / 2, expected_pcm);
            assert_eq!(
                audio_events + usize::from(mode == Variant::LateLastAudio),
                info.total_audio_packets as usize
            );
            assert_eq!(decoded_pcm(&base).0, expected);
            std::fs::write(out.join(std::format!("{name}.webm")), &input).unwrap();
            let sink = os::setup();
            let mut player = native::Player::open_bytes(&input).unwrap();
            let mut error = player.play(0).err();
            let mut ticks = 0;
            for tick in 1..=250 {
                if error.is_some() {
                    break;
                }
                ticks = tick;
                sink.borrow_mut().advance(960);
                error = player.tick(tick * 20).err();
                assert_ne!(player.state(), State::Ended, "unsupported mux is not EOF");
            }
            let error = error.expect("must reject the cycle within 250 ticks, not wait 40s");
            assert_eq!(error, Error::UnsupportedInterleave);
            assert_eq!(
                std::format!("{error}"),
                "UnsupportedInterleave: WebM video blocks audio before track end"
            );
            let audio = sink.borrow();
            std::println!("interleave-guard name={name} decoder_eof_video={} decoder_eof_pcm={} decoder_eof_packets={}/{} error={error:?} ticks={ticks} state={:?} position_ms={} player_video={} player_packets={}/{} played={} queued={} closed={} ring_blocks={}",
                info.video_frames, expected.len()/2, info.audio_packets, info.total_audio_packets,
                player.state(), player.position_ms(), player.info().video_frames,
                player.info().audio_packets, info.total_audio_packets, audio.played, audio.queued,
                !audio.open, player.selection_stats().ring_blocks);
            assert_eq!(player.state(), State::Error);
            assert!(audio.queued == 0 && !audio.open && audio.closes == 1);
            assert_eq!(audio.pcm, expected[..audio.pcm.len()]);
            assert!(player.info().audio_packets < info.total_audio_packets);
            assert_eq!(audio.drain_calls, 0);
            if mode == Variant::LateLastAudio {
                assert_eq!(audio.pcm, expected);
            }
            drop(audio);
            drop(player);
            assert!(!sink.borrow().open && sink.borrow().closes == 1);
            assert_eq!(MAPPED_PAGES.load(Ordering::Relaxed), baseline);
        }
    }
    #[test]
    #[ignore = "requires original CC0 fixtures; simulate hardware progress during decode"]
    fn fresh_pcm_progress_and_effective_eos_precede_interleave_rejection() {
        use crate::media::State;
        let _serial = SERIAL.lock().unwrap();
        let baseline = MAPPED_PAGES.load(Ordering::Relaxed);
        let root = std::path::PathBuf::from(std::env::var("MINIK_MODERN_FIXTURE").unwrap());
        for tail in [false, true] {
            let mut input = std::fs::read(root.join(if tail {
                "video-tail.webm"
            } else {
                "modern.webm"
            }))
            .unwrap();
            if tail {
                let mut changes = 0;
                let reordered = variant(&input, Variant::PlayableLateAudio, 0, &mut changes);
                assert_eq!(changes, 1);
                assert_eq!(decoded_pcm(&input).0, decoded_pcm(&reordered).0);
                input = reordered;
            }
            let (expected, info, _) = decoded_pcm(&input);
            let sink = os::setup();
            if tail {
                sink.borrow_mut().max_write = 128;
            }
            let mut player = native::Player::open_bytes(&input).unwrap();
            player.play(0).unwrap();
            assert_eq!(player.position_ms(), 0);
            assert!(sink.borrow().queued > 0 && sink.borrow().running);
            sink.borrow_mut().drain_after_decode = true;
            if !tail {
                sink.borrow_mut().advance(960);
                let before_decode_ms = sink.borrow().played * 1000 / 48000;
                let blocks = player.selection_stats().ring_blocks;
                player.tick(20).unwrap();
                assert_eq!(player.state(), State::Playing);
                assert!(player.position_ms() > before_decode_ms);
                assert!(player.selection_stats().ring_blocks > blocks);
                assert!(sink.borrow().decode_drains > 0 && sink.borrow().queued == 0);
                assert!(player.info().audio_packets < info.total_audio_packets);
                let (timestamp, position) = player.frame_timing().unwrap();
                assert!(timestamp <= position);
                sink.borrow_mut().drain_after_decode = false;
            }
            let mut saw_eos_boundary = false;
            for tick in 1..=4000 {
                let now = 20 + tick * 4;
                let calls = sink.borrow().drain_calls;
                let packets = player.info().audio_packets;
                let written = sink.borrow().pcm.len();
                let blocks = player.selection_stats().ring_blocks;
                sink.borrow_mut().advance(192);
                player.tick(now).unwrap();
                if tail && calls == 0 && sink.borrow().drain_calls == 1 {
                    assert_eq!(player.info().audio_packets, info.total_audio_packets);
                    assert_eq!(sink.borrow().pcm, expected);
                    assert_eq!(sink.borrow().queued_at_drain, Some(0));
                    assert!(packets < info.total_audio_packets || written < expected.len());
                    assert!(
                        player.selection_stats().ring_blocks > blocks,
                        "effective EOS must allow DRAIN with a blocked future-video ring"
                    );
                    let (queued, timestamp) = player.queued_timing();
                    assert_eq!(queued, FRAME_SLOTS - 1);
                    assert!(timestamp > player.frame_timing().unwrap().1);
                    saw_eos_boundary = true;
                }
                if let Some((timestamp, position)) = player.frame_timing() {
                    assert!(timestamp <= position);
                }
                if player.state() == State::Ended {
                    break;
                }
            }
            assert_eq!(player.state(), State::Ended);
            assert_eq!(sink.borrow().pcm, expected);
            assert_eq!(sink.borrow().played, expected.len() as u64 / 2);
            assert_eq!(sink.borrow().drain_calls, 1);
            assert!(sink.borrow().decode_drains > 0);
            assert_eq!(saw_eos_boundary, tail);
            let stats = player.selection_stats();
            assert_eq!(stats.selected + stats.dropped, info.video_frames);
            std::println!("interleave-positive tail={tail} pcm={} decode_drains={} drain_queued={:?} selected={} dropped={}",
                expected.len()/2, sink.borrow().decode_drains, sink.borrow().queued_at_drain,
                stats.selected, stats.dropped);
            drop(player);
            assert!(!sink.borrow().open && sink.borrow().closes == 1);
            assert_eq!(MAPPED_PAGES.load(Ordering::Relaxed), baseline);
        }
    }
    #[test]
    #[ignore = "requires the retained original CC0 modern fixtures"]
    fn production_player_tail_starvation_partial_pcm_and_cleanup() {
        use crate::media::State;
        let _serial = SERIAL.lock().unwrap();
        let baseline = MAPPED_PAGES.load(Ordering::Relaxed);
        let root = std::path::PathBuf::from(std::env::var("MINIK_MODERN_FIXTURE").unwrap());
        let original = std::fs::read(root.join("modern.webm")).unwrap();
        let (original_pcm, _, _) = decoded_pcm(&original);
        let mut cases = std::vec![
            (None, original.clone()),
            (None, std::fs::read(root.join("video-tail.webm")).unwrap())
        ];
        for mode in [
            Variant::AudioLonger,
            Variant::Preskip,
            Variant::LastZero,
            Variant::UnknownCluster,
        ] {
            let mut changes = 0;
            let input = variant(&original, mode, 0, &mut changes);
            assert!(changes > 0);
            cases.push((Some(mode), input));
        }
        cases.push((
            None,
            std::fs::read(std::env::var("MINIK_MODERN_PUBLIC_FIXTURE").unwrap()).unwrap(),
        ));
        for (case, (mode, input)) in cases.into_iter().enumerate() {
            let public = mode.is_none() && case > 1;
            let (expected, info, audio_events) = decoded_pcm(&input);
            match mode {
                Some(Variant::AudioLonger) => {
                    assert_eq!(info.video_frames, 30);
                    assert_eq!(expected, original_pcm);
                }
                Some(Variant::Preskip) => {
                    assert_eq!(info.total_audio_packets - audio_events as u64, 2);
                    assert_eq!(expected, original_pcm[(1920 - 312) * 2..]);
                }
                Some(Variant::LastZero) => {
                    assert_eq!(info.total_audio_packets - audio_events as u64, 1);
                    assert_eq!(expected, original_pcm[..original_pcm.len() - 312 * 2]);
                }
                Some(Variant::UnknownCluster) => assert_eq!(expected, original_pcm),
                _ => {}
            }
            let sink = os::setup();
            sink.borrow_mut().block_writes = 2;
            if matches!(mode, Some(Variant::Preskip | Variant::LastZero)) {
                sink.borrow_mut().max_write = 128;
            }
            let mut player = native::Player::open_bytes(&input).unwrap();
            player.play(0).unwrap();
            assert_eq!(player.position_ms(), 0);
            player.tick(1000).unwrap();
            assert_eq!(
                player.position_ms(),
                0,
                "pre-EOS empty output must not become a tail"
            );
            let (mut now, mut paused, mut pending_last, mut forced_last_stall) =
                (1000, false, false, false);
            let step = if case == 0 || public { 200 } else { 4 };
            for _ in 0..20000 {
                now += step;
                sink.borrow_mut().advance(step * 48);
                player.tick(now).unwrap();
                if let Some((timestamp, position)) = player.frame_timing() {
                    assert!(timestamp <= position);
                }
                let audio = sink.borrow();
                if !audio.draining || audio.queued != 0 {
                    assert!(player.position_ms() <= audio.played * 1000 / 48000);
                }
                if player.info().audio_packets == info.total_audio_packets
                    && audio.pcm.len() < expected.len()
                {
                    pending_last = true;
                    assert!(!audio.draining, "last packet PCM is still pending");
                }
                let stall = pending_last && !forced_last_stall && audio.pcm.len() < expected.len();
                drop(audio);
                if stall {
                    forced_last_stall = true;
                    sink.borrow_mut().advance(48000);
                    sink.borrow_mut().block_writes = 2;
                    now += 1000;
                    player.tick(now).unwrap();
                    let position = player.position_ms();
                    now += 1000;
                    player.tick(now).unwrap();
                    assert_eq!(
                        player.position_ms(),
                        position,
                        "pending last PCM is not EOS"
                    );
                }
                if !paused
                    && ((case == 0 && player.position_ms() >= 1000)
                        || (case == 1 && player.position_ms() >= 3000))
                {
                    if case == 1 {
                        assert!(sink.borrow().draining && sink.borrow().queued == 0);
                    }
                    player.pause(now).unwrap();
                    let position = player.position_ms();
                    now += 4000;
                    sink.borrow_mut().advance(192000);
                    assert!(!player.tick(now).unwrap());
                    assert_eq!(player.position_ms(), position);
                    player.play(now).unwrap();
                    assert_eq!(player.position_ms(), position);
                    paused = true;
                }
                if player.state() == State::Ended {
                    break;
                }
            }
            assert_eq!(player.state(), State::Ended, "case {case:?}");
            assert_eq!(
                sink.borrow().pcm,
                expected,
                "PCM order/completeness case {case}"
            );
            assert_eq!(sink.borrow().played, expected.len() as u64 / 2);
            assert_eq!(sink.borrow().drain_calls, 1);
            let stats = player.selection_stats();
            assert!(stats.selected > 0);
            assert_eq!(stats.selected + stats.dropped, info.video_frames);
            if case == 0 {
                assert!(stats.dropped > 0 && paused);
            }
            if public {
                assert!(stats.dropped > 0 && stats.ring_blocks > 0);
            }
            if case == 1 {
                assert!(paused && player.position_ms() >= 3900);
            }
            if mode == Some(Variant::Preskip) {
                assert!(pending_last && forced_last_stall);
            }
            if mode == Some(Variant::AudioLonger) {
                assert!(player.position_ms() >= 4000);
            }
            std::println!("host-player case={case} mode={mode:?} selected={} dropped={} ring_blocks={} pcm={} packets={}/{} position_ms={}",
                stats.selected, stats.dropped, stats.ring_blocks, expected.len()/2, player.info().audio_packets, info.total_audio_packets, player.position_ms());
            player.cancel();
            assert!(!sink.borrow().open && sink.borrow().closes == 1);
            assert!(player.frame().is_none() && player.play(now).is_err());
            assert_eq!(
                MAPPED_PAGES.load(Ordering::Relaxed),
                baseline + (RGB_LIMIT * FRAME_SLOTS + 4095) / 4096
            );
            drop(player);
            assert_eq!(MAPPED_PAGES.load(Ordering::Relaxed), baseline);
        }
        let mut changes = 0;
        let broken = variant(&original, Variant::TruncatedGroup, 0, &mut changes);
        assert!(changes > 0 && Decoder::open_bytes(&broken).is_err());
        assert_eq!(MAPPED_PAGES.load(Ordering::Relaxed), baseline);
        for fail_clock in [false, true] {
            let sink = os::setup();
            sink.borrow_mut().max_write = 128;
            let mut player = native::Player::open_bytes(&original).unwrap();
            player.play(10).unwrap();
            assert!(!sink.borrow().pcm.is_empty());
            if fail_clock {
                assert!(matches!(player.tick(9), Err(Error::Clock)));
                assert_eq!(player.state(), State::Error);
                assert!(!sink.borrow().open && sink.borrow().closes == 1);
            }
            player.cancel();
            assert!(player.frame().is_none() && player.play(10).is_err());
            assert!(!sink.borrow().open && sink.borrow().closes == 1);
            drop(player);
            assert_eq!(MAPPED_PAGES.load(Ordering::Relaxed), baseline);
        }
    }
    #[cfg(not(target_os = "none"))]
    #[test]
    #[ignore = "host-only startup timing with retained original and public fixtures"]
    fn host_preflight_startup_cost() {
        unsafe extern "C" {
            fn minik_modern_last_preflight_ns() -> u64;
        }
        let _serial = SERIAL.lock().unwrap();
        let root = std::path::PathBuf::from(std::env::var("MINIK_MODERN_FIXTURE").unwrap());
        for path in [
            root.join("modern.webm"),
            root.join("video-tail.webm"),
            std::path::PathBuf::from(std::env::var("MINIK_MODERN_PUBLIC_FIXTURE").unwrap()),
        ] {
            let input = std::fs::read(&path).unwrap();
            let (mut preflight, mut open) = (std::vec::Vec::new(), std::vec::Vec::new());
            for _ in 0..11 {
                let before = std::time::Instant::now();
                let decoder = Decoder::open_bytes(&input).unwrap();
                open.push(before.elapsed().as_nanos());
                let elapsed = unsafe { minik_modern_last_preflight_ns() };
                assert_ne!(elapsed, u64::MAX, "host monotonic clock unavailable");
                preflight.push(elapsed);
                assert_eq!(decoder.info().video_frames, 0);
                assert_eq!(decoder.info().audio_packets, 0);
            }
            preflight.sort_unstable();
            open.sort_unstable();
            let decoder = Decoder::open_bytes(&input).unwrap();
            std::println!("host-startup file={} bytes={} samples=11 preflight-ns-p50={} preflight-ns-max={} open-ns-p50={} open-ns-max={} header-bytes={} info={:?}",
                    path.display(), input.len(), preflight[5], preflight[10], open[5], open[10],
                    unsafe { minik_modern_header_size() }, decoder.info());
        }
    }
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
                    std::println!(
                        "public fixture decoded videos={video} audio_frames={audio} info={:?}",
                        decoder.info()
                    );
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
