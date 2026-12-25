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
}

impl Drop for Display {
    fn drop(&mut self) {
        let code = unsafe { raw_syscall(DISPLAY_RELEASE, 0, 0, 0, 0) };
        if code < 0 {
            crate::eprintln!("display: release error {code}");
        }
    }
}
