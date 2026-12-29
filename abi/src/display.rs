//! Native display protocol v1. No physical addresses or device mappings cross ABI.
pub const DISPLAY_ACQUIRE: u64 = 245;
pub const DISPLAY_SPAN: u64 = 246;
pub const DISPLAY_INPUT: u64 = 247;
pub const DISPLAY_RELEASE: u64 = 248;
pub const DISPLAY_BLOCK: u64 = 314;
pub const DESKTOP_WAIT: u64 = 316;
pub const DISPLAY_BLOCK_PIXELS: usize = 4096;
pub const DISPLAY_BLOCK_ROWS: u64 = 32;

/// Source extent including row padding, bounded before copying or device writes.
pub fn pixel_block_len(width: u64, height: u64, stride: u64) -> Option<usize> {
    if width == 0 || width > 2560 || height == 0 || height > DISPLAY_BLOCK_ROWS || stride < width {
        return None;
    }
    let length = (height - 1).checked_mul(stride)?.checked_add(width)?;
    (length <= DISPLAY_BLOCK_PIXELS as u64).then_some(length as usize)
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct DisplayBlock {
    pub x: u64,
    pub y: u64,
    pub width: u64,
    pub height: u64,
    /// Source row pitch in u32 pixels; padding is not displayed.
    pub stride: u64,
    pub pixels: u64,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct DesktopWait {
    /// Absolute monotonic deadline; zero is a nonblocking readiness check.
    pub deadline_ms: u64,
    /// Optional aligned AtomicU32, zero disables the completion source.
    pub futex_ptr: u64,
    pub futex_expected: u64,
    /// In/out PollFd array, using the existing descriptor readiness flags.
    pub fds: u64,
    pub count: u64,
    /// Readiness mask (1/2/4/8). Deadline bit8 is mandatory.
    pub events: u64,
}
pub const DESKTOP_READY_INPUT: u64 = 1;
pub const DESKTOP_READY_COMPLETION: u64 = 2;
pub const DESKTOP_READY_FDS: u64 = 4;
pub const DESKTOP_READY_DEADLINE: u64 = 8;

#[cfg(test)]
mod block_tests {
    use super::*;

    #[test]
    fn bounded_strided_extent_not_just_visible_pixels() {
        assert_eq!(pixel_block_len(128, 32, 128), Some(4096));
        assert_eq!(pixel_block_len(80, 2, 960), Some(1040));
        assert_eq!(pixel_block_len(2560, 1, 2560), Some(2560));
        for (w, h, stride) in [
            (0, 1, 1), (1, 0, 1), (2561, 1, 2561), (1, 33, 1),
            (8, 1, 7), (128, 32, 129), (1, 2, u64::MAX),
            (1, u64::MAX, 1),
        ] {
            assert_eq!(pixel_block_len(w, h, stride), None);
        }
    }
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct DisplayInfo {
    pub width: u64,
    pub height: u64,
    pub pitch: u64,
    pub bits_per_pixel: u64,
    pub red_shift: u64,
    pub green_shift: u64,
    pub blue_shift: u64,
    pub max_span: u64,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct DisplaySpan {
    pub x: u64,
    pub y: u64,
    pub count: u64,
    /// Pointer to count native-endian u32 pixels in protocol 0x00RRGGBB.
    pub pixels: u64,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct DisplayInput {
    /// 1: PS/2 set-1 key, 2: relative pointer, 3: input loss (cancel drag).
    pub kind: u64,
    /// Set-1 scan code, bit 8 extended, bit 7 release; no text translation.
    pub key: u64,
    pub dx: i64,
    pub dy: i64,
    pub buttons: u64,
    /// Cumulative malformed/overflow/controller-error count for this lease.
    pub errors: u64,
}
