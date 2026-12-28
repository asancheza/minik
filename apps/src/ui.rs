//! Native UI font metrics and bounded RGB565 wallpaper format, independent of display ABI.
// Two coverage pixels per byte, high nibble first; Inter prefixes 95 advance bytes.
pub const FONT: &[u8] = include_bytes!("../assets/mono-gray.bin");
pub const LATIN_CHARACTERS: &str = "¡¿ÁÉÍÑÓÚÜáéíñóúü°·©–—‘’“”…";
const LATIN: &[u8] = include_bytes!("../assets/latin-gray.bin");
pub const INTER: &[u8] = include_bytes!("../assets/inter-gray.bin");
#[cfg(test)]
pub const INTER2: &[u8] = include_bytes!("../assets/inter-gray-32.bin");
pub const WALLPAPER: &[u8] = include_bytes!("../assets/dusk-2560.mwp");
#[cfg(test)]
pub const PHOTO: &[u8] = include_bytes!("../assets/earthrise.mwp");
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
/// Explicit bitmap fallback for web sizes not present in the bundled atlas.
pub fn web_text_advance(size: u16) -> i32 {
    if size <= 32 {
        text_advance(size)
    } else {
        (i32::from(size) * 3 + 4) / 5
    }
}
pub fn web_text_height(size: u16) -> i32 {
    if size <= 32 {
        text_height(size)
    } else {
        i32::from(size) + (i32::from(size) + 3) / 4
    }
}
pub fn web_character_coverage(
    character: char,
    size: u16,
    scale: i32,
    large: &[u8],
    x: usize,
    y: usize,
) -> u8 {
    if size <= 32 {
        return character_coverage(character, size, scale, large, x, y);
    }
    let width = web_text_advance(size) as usize * scale as usize;
    let height = web_text_height(size) as usize * scale as usize;
    if x >= width || y >= height {
        return 0;
    }
    character_coverage(character, 32, 1, &[], x * 20 / width, y * 40 / height)
}
pub fn text_character_supported(character: char) -> bool {
    character.is_ascii() || character == '\u{a0}' || LATIN_CHARACTERS.contains(character)
}
pub fn character_coverage(
    character: char,
    size: u16,
    scale: i32,
    large: &[u8],
    x: usize,
    y: usize,
) -> u8 {
    if character == '\u{a0}' {
        return 0;
    }
    let Some(index) = LATIN_CHARACTERS.chars().position(|c| c == character) else {
        return scaled_coverage(
            if character.is_ascii() {
                character as u8
            } else {
                b'?'
            },
            size,
            scale,
            large,
            x,
            y,
        );
    };
    let physical = font_size(size) * scale as u16;
    let (size, x, y) = if physical <= 32 {
        (physical, x, y)
    } else {
        (font_size(size), x / scale as usize, y / scale as usize)
    };
    let width = text_advance(size) as usize;
    let height = text_height(size) as usize;
    if x >= width || y >= height {
        return 0;
    }
    let mut offset = 0;
    for smaller in [8, 12, 16, 24, 32] {
        if smaller == size {
            break;
        }
        offset += LATIN_CHARACTERS.chars().count()
            * text_advance(smaller) as usize
            * text_height(smaller) as usize;
    }
    unpack(LATIN, offset + index * width * height + y * width + x)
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
    if x >= width || y >= height {
        return 0;
    }
    let byte = if (32..127).contains(&byte) {
        byte
    } else {
        b'?'
    };
    let index = font_offset(size) + (byte - 32) as usize * width * height + y * width + x;
    unpack(FONT, index)
}
pub fn terminal_coverage(symbol: char, scale: i32, large: &[u8], x: usize, y: usize) -> u8 {
    if symbol.is_ascii() || symbol == '·' {
        return character_coverage(symbol, 16, scale, large, x, y);
    }
    let (x, y) = (x / scale as usize, y / scale as usize);
    if x >= 10 || y >= 20 {
        return 0;
    }
    let directions = match symbol {
        '─' => 3,
        '│' => 12,
        '┌' => 10,
        '┐' => 9,
        '└' => 6,
        '┘' => 5,
        '├' => 14,
        '┤' => 13,
        '┬' => 11,
        '┴' => 7,
        '┼' => 15,
        _ => 0,
    };
    let border = (y == 9 && ((x <= 4 && directions & 1 != 0) || (x >= 4 && directions & 2 != 0)))
        || (x == 4 && ((y <= 9 && directions & 4 != 0) || (y >= 9 && directions & 8 != 0)));
    let chevrons = if (6..14).contains(&y) {
        let distance = if y < 10 { 9 - y } else { y - 10 };
        match symbol {
            '«' => x == 1 + distance || x == 5 + distance,
            '»' => x == 4 - distance || x == 8 - distance,
            _ => false,
        }
    } else {
        false
    };
    if border || chevrons {
        255
    } else {
        0
    }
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
fn proportional_byte(character: char) -> Option<u8> {
    if character == '\u{a0}' {
        Some(b' ')
    } else if (' '..='~').contains(&character) {
        Some(character as u8)
    } else {
        None
    }
}
pub fn proportional_advance(character: char, size64: u16) -> Option<i32> {
    proportional_byte(character).map(|byte| (ui_advance(byte) * i32::from(size64) + 8) / 16)
}
pub fn proportional_height(size64: u16) -> i32 {
    (20 * i32::from(size64) + 16 * 64 - 1) / (16 * 64)
}
pub fn proportional_coverage(
    character: char,
    size64: u16,
    scale: i32,
    atlas: &[u8],
    x: usize,
    y: usize,
) -> u8 {
    let Some(byte) = proportional_byte(character) else {
        return 0;
    };
    let physical = usize::from(size64) * scale.max(1) as usize;
    if physical == 0 {
        return 0;
    }
    let source_scale = if atlas.len() == 95 * 40 * 40 / 2 {
        2
    } else {
        1
    };
    let sx = x * 16 * 64 * source_scale / physical;
    let sy = y * 16 * 64 * source_scale / physical;
    if sx >= 20 * source_scale || sy >= 20 * source_scale {
        return 0;
    }
    ui_scaled_coverage(byte, source_scale as i32, atlas, sx, sy)
}
pub fn ui_coverage(byte: u8, x: usize, y: usize) -> u8 {
    let byte = if (32..127).contains(&byte) {
        byte
    } else {
        b'?'
    };
    unpack(&INTER[95..], (byte - 32) as usize * 400 + y * 20 + x)
}
pub fn ui_scaled_coverage(byte: u8, scale: i32, atlas: &[u8], x: usize, y: usize) -> u8 {
    if scale == 1 {
        return ui_coverage(byte, x, y);
    }
    let byte = if (32..127).contains(&byte) {
        byte
    } else {
        b'?'
    };
    unpack(atlas, (byte - 32) as usize * 1600 + y * 40 + x)
}
pub const LARGE_FONT_BYTES: usize = 230850;
pub fn scaled_coverage(byte: u8, size: u16, scale: i32, large: &[u8], x: usize, y: usize) -> u8 {
    let physical = font_size(size) * scale as u16;
    if physical <= 32 {
        return coverage(byte, physical, x, y);
    }
    let (width, height, offset) = if physical == 48 {
        (29, 60, 0)
    } else {
        (39, 80, 165300)
    };
    if x >= width || y >= height {
        return 0;
    }
    let byte = if (32..127).contains(&byte) {
        byte
    } else {
        b'?'
    };
    unpack(
        large,
        offset + (byte - 32) as usize * width * height + y * width + x,
    )
}
pub fn blend(background: u32, foreground: u32, alpha: u8) -> u32 {
    let a = u32::from(alpha);
    let channel = |shift: u32| -> u32 {
        (((background >> shift) & 255) * (255 - a) + ((foreground >> shift) & 255) * a + 127) / 255
    };
    channel(16) << 16 | channel(8) << 8 | channel(0)
}

pub fn wallpaper_size(data: &[u8]) -> Option<(usize, usize)> {
    if data.len() >= 8 && &data[..4] == b"MWP2" {
        return compressed_size(data);
    }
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
fn offset(data: &[u8], y: usize) -> Option<usize> {
    let bytes = data.get(8 + y * 4..12 + y * 4)?;
    Some(u32::from_le_bytes(bytes.try_into().ok()?) as usize)
}
fn compressed_size(data: &[u8]) -> Option<(usize, usize)> {
    let w = u16::from_le_bytes([data[4], data[5]]) as usize;
    let h = u16::from_le_bytes([data[6], data[7]]) as usize;
    if w == 0
        || h == 0
        || w > 2560
        || h > 1600
        || data.len() > 1024 * 1024
        || offset(data, 0)? != 8 + (h + 1) * 4
        || offset(data, h)? != data.len()
    {
        return None;
    }
    for y in 0..h {
        let row = data.get(offset(data, y)?..offset(data, y + 1)?)?;
        if row.len() % 4 != 0 {
            return None;
        }
        let mut pixels = 0;
        for run in row.chunks_exact(4) {
            let length = u16::from_le_bytes([run[0], run[1]]) as usize;
            if length == 0 {
                return None;
            }
            pixels += length;
            if pixels > w {
                return None;
            }
        }
        if pixels != w {
            return None;
        }
    }
    Some((w, h))
}
/// Decode one validated resource scanline; no full-screen image allocation.
pub fn wallpaper_row(data: &[u8], w: usize, y: usize, row: &mut [u16; 2560]) {
    if &data[..4] == b"MWP2" {
        let start = offset(data, y).expect("validated row");
        let end = offset(data, y + 1).expect("validated row");
        let mut x = 0;
        for run in data[start..end].chunks_exact(4) {
            let count = u16::from_le_bytes([run[0], run[1]]) as usize;
            row[x..x + count].fill(u16::from_le_bytes([run[2], run[3]]));
            x += count;
        }
    } else {
        for (x, pixel) in row[..w].iter_mut().enumerate() {
            let at = 8 + (y * w + x) * 2;
            *pixel = u16::from_le_bytes([data[at], data[at + 1]]);
        }
    }
}
pub fn rgb565(v: u16) -> u32 {
    let v = u32::from(v);
    ((v >> 11) * 255 / 31) << 16 | (((v >> 5) & 63) * 255 / 63) << 8 | (v & 31) * 255 / 31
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
    fn proportional_fallback_preserves_fractional_widths_and_actual_atlas_pixels() {
        let size = 40 * 64 + 8;
        assert!(proportional_advance('i', size) < proportional_advance('W', size));
        assert!(proportional_advance('W', size) > proportional_advance('W', 40 * 64));
        assert_eq!(
            proportional_advance('\u{a0}', size),
            proportional_advance(' ', size)
        );
        assert_eq!(proportional_advance('é', size), None);
        for y in 0..40 {
            for x in 0..40 {
                assert_eq!(
                    proportional_coverage('W', 16 * 64, 2, INTER2, x, y),
                    ui_scaled_coverage(b'W', 2, INTER2, x, y)
                );
            }
        }
        assert_eq!(proportional_coverage('W', 16 * 64, 2, INTER2, 40, 0), 0);
    }
    #[test]
    fn oversized_web_bitmap_fallback_is_bounded_and_matches_its_declared_metrics() {
        assert_eq!((web_text_advance(56), web_text_height(56)), (34, 70));
        assert_eq!(web_text_advance(17), text_advance(17));
        assert_eq!(web_text_height(17), text_height(17));
        for character in ['A', 'é', '\u{a0}', '漢'] {
            for scale in [1, 2] {
                let width = web_text_advance(56) as usize * scale as usize;
                let height = web_text_height(56) as usize * scale as usize;
                let mut ink = 0;
                for y in 0..height {
                    for x in 0..width {
                        let alpha = web_character_coverage(character, 56, scale, &[], x, y);
                        assert_eq!(
                            alpha,
                            character_coverage(
                                character,
                                32,
                                1,
                                &[],
                                x * 20 / width,
                                y * 40 / height
                            )
                        );
                        ink += usize::from(alpha != 0);
                    }
                }
                assert_eq!(ink != 0, character != '\u{a0}');
                assert_eq!(
                    web_character_coverage(character, 56, scale, &[], width, 0),
                    0
                );
                assert_eq!(
                    web_character_coverage(character, 56, scale, &[], 0, height),
                    0
                );
            }
        }
    }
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
        assert_eq!(wallpaper_size(PHOTO), Some((320, 200)));
        assert_eq!(wallpaper_size(&PHOTO[..100]), None);
        assert_eq!(wallpaper_size(b"MWP1\0\0\0\0"), None);
        let mut small = b"MWP1\x01\0\x01\0\0\0".to_vec();
        assert_eq!(wallpaper_size(&small), Some((1, 1)));
        small.push(0);
        assert_eq!(wallpaper_size(&small), None);
    }
    #[test]
    fn high_resolution_resource_is_exact_bounded_and_rejects_bad_runs() {
        let image = include_bytes!("../assets/dusk-2560.mwp");
        assert_eq!(wallpaper_size(image), Some((2560, 1600)));
        assert!(image.len() <= 1024 * 1024);
        let mut row = [0u16; 2560];
        wallpaper_row(image, 2560, 799, &mut row);
        assert_ne!(row[0], row[1800]);
        assert_eq!(wallpaper_size(&image[..image.len() - 1]), None);
        let mut bad = image.to_vec();
        let at = offset(image, 0).unwrap();
        bad[at] = 0;
        bad[at + 1] = 0;
        assert_eq!(wallpaper_size(&bad), None);
        assert_eq!(INTER2.len(), 95 * 40 * 40 / 2);
        assert!((0..1600).any(|n| ui_scaled_coverage(b'A', 2, INTER2, n % 40, n / 40) > 0));
    }
}
