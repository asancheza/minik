//! Native display protocol v1. No physical addresses or device mappings cross ABI.
pub const DISPLAY_ACQUIRE: u64 = 245;
pub const DISPLAY_SPAN: u64 = 246;
pub const DISPLAY_INPUT: u64 = 247;
pub const DISPLAY_RELEASE: u64 = 248;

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
