//! PID-owned AC97 PCM and display-scoped master; no user DMA/MMIO pointers.
use crate::{
    raw_syscall, AudioStatus, Result, AUDIO_CLOSE, AUDIO_CONTROL, AUDIO_OPEN, AUDIO_STATUS,
    AUDIO_WRITE,
};

pub struct Output;

pub struct Capture {
    handle: u64,
}
impl Capture {
    pub fn open(source: u64) -> Result<Self> {
        let handle =
            crate::result(unsafe { raw_syscall(crate::AUDIO_CAPTURE_OPEN, source, 0, 0, 0) })?;
        Ok(Self {
            handle: handle as u64,
        })
    }
    pub fn read(&self, packet: &mut crate::AudioPacket) -> Result<()> {
        crate::result(unsafe {
            raw_syscall(
                crate::AUDIO_CAPTURE_READ,
                self.handle,
                packet as *mut _ as u64,
                0,
                0,
            )
        })
        .map(|_| ())
    }
    pub fn close(mut self) -> Result<()> {
        let handle = core::mem::replace(&mut self.handle, 0);
        crate::result(unsafe { raw_syscall(crate::AUDIO_CAPTURE_CLOSE, handle, 0, 0, 0) })
            .map(|_| ())
    }
}
impl Drop for Capture {
    fn drop(&mut self) {
        if self.handle == 0 {
            return;
        }
        let code = unsafe { raw_syscall(crate::AUDIO_CAPTURE_CLOSE, self.handle, 0, 0, 0) };
        if code < 0 {
            crate::eprintln!(
                "audio capture close: {} ({code})",
                crate::error_message(code)
            );
        }
    }
}

pub fn master() -> Result<(u16, bool)> {
    let result = unsafe { raw_syscall(AUDIO_CONTROL, crate::AUDIO_MASTER_GET, 0, 0, 0) };
    if result < 0 {
        return Err(result);
    }
    let value = result as u64;
    if value & !0x1ffff != 0 || value & 0xffff > 1000 {
        return Err(crate::INVALID);
    }
    Ok(((value & 0xffff) as u16, value & 0x10000 != 0))
}

pub fn set_master(volume: u16, muted: bool) -> Result<()> {
    let value = u64::from(volume) | (u64::from(muted) << 16);
    let result = unsafe { raw_syscall(AUDIO_CONTROL, crate::AUDIO_MASTER_SET, value, 0, 0) };
    if result < 0 {
        Err(result)
    } else {
        Ok(())
    }
}

impl Output {
    pub fn open() -> Result<Self> {
        let result = unsafe { raw_syscall(AUDIO_OPEN, 48000, 2, 16, 0) };
        if result < 0 {
            Err(result)
        } else {
            Ok(Self)
        }
    }
    pub fn write(&self, samples: &[i16]) -> Result<usize> {
        let result = unsafe {
            raw_syscall(
                AUDIO_WRITE,
                samples.as_ptr() as u64,
                samples.len() as u64,
                0,
                0,
            )
        };
        if result < 0 {
            Err(result)
        } else {
            Ok(result as usize)
        }
    }
    pub fn status(&self) -> Result<AudioStatus> {
        let mut status = AudioStatus::default();
        let result = unsafe { raw_syscall(AUDIO_STATUS, &mut status as *mut _ as u64, 0, 0, 0) };
        if result < 0 {
            Err(result)
        } else {
            Ok(status)
        }
    }
    pub fn control(&self, operation: u64, value: u64) -> Result<()> {
        let result = unsafe { raw_syscall(AUDIO_CONTROL, operation, value, 0, 0) };
        if result < 0 {
            Err(result)
        } else {
            Ok(())
        }
    }
}
impl Drop for Output {
    fn drop(&mut self) {
        let result = unsafe { raw_syscall(AUDIO_CLOSE, 0, 0, 0, 0) };
        if result < 0 {
            crate::eprintln!("audio close: {} ({result})", crate::error_message(result));
        }
    }
}
