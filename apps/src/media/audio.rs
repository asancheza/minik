//! Bounded MPEG-1 Layer-II, 48-kHz PCM decoder; native output is optional.
use super::{container, Error, Guard};
use core::{ffi::c_void, ptr::NonNull};
const INPUT: usize = 256 * 1024;
pub const MUSIC_INPUT_LIMIT: usize = 1024 * 1024;
const ARENA: usize = 64 * 1024;
pub const PAGES: usize = (INPUT + ARENA + 8192) / 4096;
const SAMPLES: usize = 2304;

unsafe extern "C" {
    fn minik_mp2_open(
        memory: *mut u8,
        capacity: usize,
        input: *mut u8,
        length: usize,
        frame_size: usize,
    ) -> *mut c_void;
    fn minik_mp2_next(handle: *mut c_void, pcm: *mut i16, capacity: usize) -> i32;
    fn minik_mp2_rewind(handle: *mut c_void);
}
struct Memory {
    pointer: NonNull<u8>,
    input_limit: usize,
    pages: usize,
}
impl Memory {
    fn new(input_limit: usize) -> Result<Self, Error> {
        let pages = (input_limit + ARENA + SAMPLES * core::mem::size_of::<i16>()).div_ceil(4096);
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
        NonNull::new(pointer)
            .map(|pointer| Self {
                pointer,
                input_limit,
                pages,
            })
            .ok_or(Error::Allocation)
    }
    fn at(&self, offset: usize) -> *mut u8 {
        unsafe { self.pointer.as_ptr().add(offset) }
    }
}
impl Drop for Memory {
    fn drop(&mut self) {
        #[cfg(target_os = "none")]
        if let Err(error) = minik_user::memory::unmap(self.pointer.as_ptr() as u64, self.pages) {
            minik_user::eprintln!("audio memory unmap: {error}");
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
fn validate(bytes: &[u8], max_frames: usize) -> Result<usize, Error> {
    let rates = [
        0usize, 32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384,
    ];
    let mut position = 0;
    let mut frame_size = 0;
    let mut mode = 0;
    while position < bytes.len() {
        let header = bytes.get(position..position + 4).ok_or(Error::Format)?;
        // MPEG-1 Layer II, no CRC/free bitrate, fixed 48kHz and no padding.
        let bitrate = usize::from(header[2] >> 4);
        if header[0] != 255
            || header[1] != 0xfd
            || !(1..=14).contains(&bitrate)
            || header[2] & 0x0e != 4
        {
            return Err(Error::Format);
        }
        let size = rates[bitrate] * 3;
        if position == 0 {
            frame_size = size;
            mode = header[3] >> 6;
        }
        if size != frame_size || header[3] >> 6 != mode {
            return Err(Error::Format);
        }
        position = position.checked_add(size).ok_or(Error::Limit)?;
        if position > bytes.len() {
            return Err(Error::Format);
        }
    }
    if frame_size == 0 || bytes.len() / frame_size > max_frames {
        return Err(Error::Limit);
    }
    Ok(frame_size)
}
pub struct Decoder {
    memory: Memory,
    handle: NonNull<c_void>,
    frames: u64,
    decoded_frames: u64,
}
impl Decoder {
    pub fn open(bytes: &[u8]) -> Result<Self, Error> {
        Self::open_profile(bytes, INPUT, 1800)
    }
    /// Explicit full-song profile; the short-video mapping and limits stay unchanged.
    pub fn open_music(bytes: &[u8]) -> Result<Self, Error> {
        Self::open_music_reader(bytes.len(), |input| {
            input.copy_from_slice(bytes);
            Ok(())
        })
    }
    /// Fill the decoder-owned input directly, reserving only the bounded file size.
    pub fn open_music_reader(
        length: usize,
        read: impl FnOnce(&mut [u8]) -> Result<(), Error>,
    ) -> Result<Self, Error> {
        if length == 0 || length > MUSIC_INPUT_LIMIT {
            return Err(Error::Limit);
        }
        let memory = Memory::new(length.div_ceil(16) * 16)?;
        read(unsafe { core::slice::from_raw_parts_mut(memory.at(0), length) })?;
        Self::finish(memory, length, 18000)
    }
    fn open_profile(bytes: &[u8], input_limit: usize, max_frames: usize) -> Result<Self, Error> {
        if bytes.is_empty() || bytes.len() > input_limit {
            return Err(Error::Limit);
        }
        let memory = Memory::new(input_limit)?;
        unsafe {
            core::ptr::copy_nonoverlapping(bytes.as_ptr(), memory.at(0), bytes.len());
        }
        Self::finish(memory, bytes.len(), max_frames)
    }
    pub fn program(bytes: &[u8]) -> Result<Option<Self>, Error> {
        let length = container::audio(bytes, None)?;
        if length == 0 {
            return Ok(None);
        }
        if length > INPUT {
            return Err(Error::Limit);
        }
        let memory = Memory::new(INPUT)?;
        let output = unsafe { core::slice::from_raw_parts_mut(memory.at(0), INPUT) };
        container::audio(bytes, Some(output))?;
        Self::finish(memory, length, 1800).map(Some)
    }
    fn finish(memory: Memory, length: usize, max_frames: usize) -> Result<Self, Error> {
        let frame_size = validate(
            unsafe { core::slice::from_raw_parts(memory.at(0), length) },
            max_frames,
        )?;
        let _guard = Guard::enter()?;
        let handle = NonNull::new(unsafe {
            minik_mp2_open(
                memory.at(memory.input_limit),
                ARENA,
                memory.at(0),
                length,
                frame_size,
            )
        })
        .ok_or(Error::Decode)?;
        Ok(Self {
            memory,
            handle,
            frames: (length / frame_size * 1152) as u64,
            decoded_frames: 0,
        })
    }
    pub fn total_frames(&self) -> u64 {
        self.frames
    }
    pub fn decoded_frames(&self) -> u64 {
        self.decoded_frames
    }
    pub fn samples(&self) -> &[i16] {
        unsafe {
            core::slice::from_raw_parts(
                self.memory
                    .at(self.memory.input_limit + ARENA)
                    .cast::<i16>(),
                SAMPLES,
            )
        }
    }
    pub fn decode(&mut self) -> Result<bool, Error> {
        let _guard = Guard::enter()?;
        let result = unsafe {
            minik_mp2_next(
                self.handle.as_ptr(),
                self.memory
                    .at(self.memory.input_limit + ARENA)
                    .cast::<i16>(),
                SAMPLES,
            )
        };
        if result < 0 {
            return Err(Error::Decoder(result));
        }
        if result == 0 {
            return Ok(false);
        }
        self.decoded_frames += result as u64;
        Ok(true)
    }
    pub fn rewind(&mut self) -> Result<(), Error> {
        let _guard = Guard::enter()?;
        unsafe {
            minik_mp2_rewind(self.handle.as_ptr());
        }
        self.decoded_frames = 0;
        Ok(())
    }
}

#[cfg(target_os = "none")]
pub struct Playback {
    pub decoder: Decoder,
    output: Option<minik_user::audio::Output>,
    pending_start: usize,
    pending_end: usize,
    base_frames: u64,
    ended: bool,
}
#[cfg(target_os = "none")]
impl Playback {
    pub fn new(decoder: Decoder) -> Self {
        Self {
            decoder,
            output: None,
            pending_start: 0,
            pending_end: 0,
            base_frames: 0,
            ended: false,
        }
    }
    pub fn supported(&self) -> bool {
        self.output.is_some()
    }
    pub fn attach(&mut self) -> Result<(), Error> {
        self.output = Some(minik_user::audio::Output::open().map_err(Error::System)?);
        Ok(())
    }
    pub fn status(&self) -> Result<minik_user::AudioStatus, Error> {
        self.output
            .as_ref()
            .ok_or(Error::Decode)?
            .status()
            .map_err(Error::System)
    }
    pub fn control(&self, operation: u64, value: u64) -> Result<(), Error> {
        self.output
            .as_ref()
            .ok_or(Error::Decode)?
            .control(operation, value)
            .map_err(Error::System)
    }
    /// Bounded decode/queue fill; no waits, networking, or user DMA access.
    pub fn pump(&mut self) -> Result<u64, Error> {
        let output = self.output.as_ref().ok_or(Error::Decode)?;
        let mut status = output.status().map_err(Error::System)?;
        for _ in 0..32 {
            if status.queued_frames >= 14400 || self.ended {
                break;
            }
            if self.pending_start == self.pending_end {
                if !self.decoder.decode()? {
                    self.ended = true;
                    output
                        .control(minik_user::AUDIO_DRAIN, 0)
                        .map_err(Error::System)?;
                    break;
                }
                self.pending_start = 0;
                self.pending_end = SAMPLES;
            }
            let end = self
                .pending_end
                .min(self.pending_start + minik_user::AUDIO_MAX_SAMPLES);
            match output.write(&self.decoder.samples()[self.pending_start..end]) {
                Ok(count) => self.pending_start += count,
                Err(minik_user::WOULD_BLOCK) => break,
                Err(error) => return Err(Error::System(error)),
            }
            status = output.status().map_err(Error::System)?;
        }
        Ok((self.base_frames + status.played_frames) / 48)
    }
    pub fn play(&mut self) -> Result<(), Error> {
        self.pump()?;
        if self.ended && self.status()?.queued_frames == 0 {
            return Ok(());
        }
        self.control(minik_user::AUDIO_PLAY, 0)
    }
    pub fn pause(&self) -> Result<(), Error> {
        self.control(minik_user::AUDIO_PAUSE, 0)
    }
    pub fn seek(&mut self, milliseconds: u64) -> Result<(), Error> {
        self.control(minik_user::AUDIO_FLUSH, 0)?;
        self.decoder.rewind()?;
        let requested = milliseconds.checked_mul(48).ok_or(Error::Seek)?;
        self.base_frames = requested;
        self.ended = false;
        self.pending_start = 0;
        self.pending_end = 0;
        if requested >= self.decoder.total_frames() {
            self.ended = true;
            self.control(minik_user::AUDIO_DRAIN, 0)?;
            return Ok(());
        }
        while self.decoder.decoded_frames() < requested {
            if !self.decoder.decode()? {
                return Err(Error::Seek);
            }
        }
        if self.decoder.decoded_frames() > requested {
            self.pending_end = SAMPLES;
            self.pending_start = (1152 - (self.decoder.decoded_frames() - requested)) as usize * 2;
        }
        Ok(())
    }
    pub fn volume(&self, volume: u16, muted: bool) -> Result<(), Error> {
        if volume > 1000 {
            return Err(Error::Limit);
        }
        self.control(
            minik_user::AUDIO_VOLUME,
            u64::from(volume) | u64::from(muted) << 16,
        )
    }
}

#[cfg(target_os = "none")]
impl Drop for Playback {
    fn drop(&mut self) {
        drop(self.output.take());
    }
}
