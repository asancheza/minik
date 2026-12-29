//! Native display v1: exclusive root/non-jail lease, bounded scanline uploads.
use crate::{
    raw_syscall, result, DisplayInfo, DisplayInput, DisplaySpan, Result, DISPLAY_ACQUIRE,
    DISPLAY_INPUT, DISPLAY_RELEASE, DISPLAY_SPAN, INVALID,
};

pub struct Display {
    pub info: DisplayInfo,
}

impl Display {
    pub fn acquire() -> Result<Self> {
        let mut info = DisplayInfo::default();
        result(unsafe { raw_syscall(DISPLAY_ACQUIRE, &mut info as *mut _ as u64, 0, 0, 0) })?;
        Ok(Self { info })
    }

    pub fn span(&self, x: u64, y: u64, pixels: &[u32]) -> Result<()> {
        if pixels.is_empty() || pixels.len() as u64 > self.info.max_span {
            return Err(INVALID);
        }
        let request = DisplaySpan {
            x,
            y,
            count: pixels.len() as u64,
            pixels: pixels.as_ptr() as u64,
        };
        result(unsafe { raw_syscall(DISPLAY_SPAN, &request as *const _ as u64, 0, 0, 0) })
            .map(|_| ())
    }

    pub fn input(&self) -> Result<Option<DisplayInput>> {
        let mut event = DisplayInput::default();
        result(unsafe { raw_syscall(DISPLAY_INPUT, &mut event as *mut _ as u64, 0, 0, 0) })
            .map(|n| if n == 0 { None } else { Some(event) })
    }

    pub fn block(&self, x: u64, y: u64, width: u64, height: u64, stride: u64, pixels: &[u32]) -> Result<()> {
        let length = crate::pixel_block_len(width, height, stride).ok_or(INVALID)?;
        if pixels.len() < length {
            return Err(INVALID);
        }
        let request = crate::DisplayBlock { x, y, width, height, stride, pixels: pixels.as_ptr() as u64 };
        result(unsafe { raw_syscall(crate::DISPLAY_BLOCK, &request as *const _ as u64, 0, 0, 0) }).map(|_| ())
    }

    pub fn wait(
        &self, deadline_ms: u64, completion: Option<(&core::sync::atomic::AtomicU32, u32)>,
        fds: &mut [crate::PollFd],
    ) -> Result<u64> {
        let (futex_ptr, futex_expected) = completion.map_or((0, 0), |(word, expected)| {
            (word as *const _ as u64, u64::from(expected))
        });
        let request = crate::DesktopWait {
            deadline_ms, futex_ptr, futex_expected, fds: fds.as_mut_ptr() as u64, count: fds.len() as u64,
        };
        result(unsafe { raw_syscall(crate::DESKTOP_WAIT, &request as *const _ as u64, 0, 0, 0) })
            .map(|flags| flags as u64)
    }
}

impl Drop for Display {
    fn drop(&mut self) {
        let code = unsafe { raw_syscall(DISPLAY_RELEASE, 0, 0, 0, 0) };
        if code < 0 {
            crate::eprintln!("display: release error {code}");
        }
    }
}
