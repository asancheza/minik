//! Native UI font metrics and bounded RGB565 wallpaper format, independent of display ABI.
// Two coverage pixels per byte, high nibble first; Inter prefixes 95 advance bytes.
pub const FONT: &[u8] = include_bytes!("../assets/mono-gray.bin");
pub const INTER: &[u8] = include_bytes!("../assets/inter-gray.bin");
pub const WALLPAPER: &[u8] = include_bytes!("../assets/earthrise.mwp");
pub const TITLE: i32 = 40;
pub const DOCK: i32 = 88;

pub fn font_size(size: u16) -> u16 {
    match size {
        0..=9 => 8,
        10..=13 => 12,
        14..=19 => 16,
        20..=27 => 24,
        _ => 32,
    }
}
pub fn text_advance(size: u16) -> i32 {
    (i32::from(font_size(size)) * 3 + 4) / 5
}
pub fn text_height(size: u16) -> i32 {
    let size = i32::from(font_size(size));
    size + (size + 3) / 4
}
/// Offset in logical coverage pixels, before nibble packing.
pub fn font_offset(size: u16) -> usize {
    match font_size(size) {
        8 => 0,
        12 => 4750,
        16 => 16150,
        24 => 35150,
        _ => 77900,
    }
}
#[inline]
pub fn coverage(byte: u8, size: u16, x: usize, y: usize) -> u8 {
    let width = text_advance(size) as usize;
    let height = text_height(size) as usize;
    let byte = if (32..127).contains(&byte) {
        byte
    } else {
        b'?'
    };
    let index = font_offset(size) + (byte - 32) as usize * width * height + y * width + x;
    unpack(FONT, index)
}
#[inline]
fn unpack(data: &[u8], index: usize) -> u8 {
    let byte = data[index / 2];
    (if index & 1 == 0 { byte >> 4 } else { byte & 15 }) * 17
}
pub fn ui_advance(byte: u8) -> i32 {
    i32::from(
        INTER[(if (32..127).contains(&byte) {
            byte
        } else {
            b'?'
        } - 32) as usize],
    )
}
pub fn ui_coverage(byte: u8, x: usize, y: usize) -> u8 {
    let byte = if (32..127).contains(&byte) {
        byte
    } else {
        b'?'
    };
    unpack(&INTER[95..], (byte - 32) as usize * 400 + y * 20 + x)
}
pub fn blend(background: u32, foreground: u32, alpha: u8) -> u32 {
    let a = u32::from(alpha);
    let channel = |shift: u32| -> u32 {
        (((background >> shift) & 255) * (255 - a) + ((foreground >> shift) & 255) * a + 127) / 255
    };
    channel(16) << 16 | channel(8) << 8 | channel(0)
}

pub fn wallpaper_size(data: &[u8]) -> Option<(usize, usize)> {
    if data.len() < 8 || &data[..4] != b"MWP1" {
        return None;
    }
    let w = u16::from_le_bytes([data[4], data[5]]) as usize;
    let h = u16::from_le_bytes([data[6], data[7]]) as usize;
    if w == 0 || h == 0 || w > 1280 || h > 800 || data.len() != 8 + w * h * 2 {
        return None;
    }
    Some((w, h))
}
pub fn wallpaper_pixel(data: &[u8], w: usize, x: usize, y: usize) -> u32 {
    let at = 8 + (y * w + x) * 2;
    let v = u16::from_le_bytes([data[at], data[at + 1]]) as u32;
    let r = (v >> 11) & 31;
    let g = (v >> 5) & 63;
    let b = v & 31;
    ((r * 255 / 31) << 16) | ((g * 255 / 63) << 8) | (b * 255 / 31)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grayscale_font_has_real_coverage_and_bounded_metrics() {
        assert_eq!((text_advance(16), text_height(16)), (10, 20));
        assert_eq!((font_offset(32) + 95 * 20 * 40) / 2, FONT.len());
        let glyph: [u8; 200] = core::array::from_fn(|n| coverage(b'A', 16, n % 10, n / 10));
        assert!(glyph.iter().any(|v| *v > 0 && *v < 255));
        assert!(glyph.iter().filter(|v| **v != 0).count() > 30);
        assert_eq!(INTER.len(), 95 + 95 * 20 * 20 / 2);
        assert_ne!(ui_advance(b'i'), ui_advance(b'W'));
        assert_eq!(blend(0, 0xffffff, 128), 0x808080);
    }
    #[test]
    fn wallpaper_rejects_truncation_dimensions_and_trailing_data() {
        assert_eq!(wallpaper_size(WALLPAPER), Some((320, 200)));
        assert_eq!(wallpaper_size(&WALLPAPER[..100]), None);
        assert_eq!(wallpaper_size(b"MWP1\0\0\0\0"), None);
        let mut small = b"MWP1\x01\0\x01\0\0\0".to_vec();
        assert_eq!(wallpaper_size(&small), Some((1, 1)));
        small.push(0);
        assert_eq!(wallpaper_size(&small), None);
    }
}
