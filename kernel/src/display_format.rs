pub fn validate(
    width: u64,
    height: u64,
    pitch: u64,
    bpp: u16,
    model: u8,
    masks: [(u8, u8); 3],
) -> Option<u64> {
    if width == 0 || height == 0 || bpp != 32 || model != 1 {
        return None;
    }
    if pitch < width.checked_mul(4)? || pitch % 4 != 0 {
        return None;
    }
    let mut used = 0u32;
    for (size, shift) in masks {
        if size != 8 || shift > 24 {
            return None;
        }
        let mask = 255u32 << shift;
        if used & mask != 0 {
            return None;
        }
        used |= mask;
    }
    let bytes = height.checked_mul(pitch)?;
    (bytes <= 64 * 1024 * 1024).then_some(bytes)
}

pub fn span(width: u64, height: u64, x: u64, y: u64, count: u64) -> bool {
    count > 0 && count <= 1024 && y < height && x.checked_add(count).is_some_and(|end| end <= width)
}

#[cfg(test)]
mod tests {
    use super::*;
    const RGB: [(u8, u8); 3] = [(8, 16), (8, 8), (8, 0)];
    #[test]
    fn modes_and_overflows() {
        assert_eq!(validate(800, 600, 3200, 32, 1, RGB), Some(1920000));
        assert_eq!(validate(800, 600, 3328, 32, 1, RGB), Some(1996800));
        for (w, h, p, b, m, masks) in [
            (u64::MAX, 600, 3200, 32, 1, RGB),
            (800, u64::MAX, 3200, 32, 1, RGB),
            (800, 600, 3196, 32, 1, RGB),
            (800, 600, 3201, 32, 1, RGB),
            (800, 600, 3200, 24, 1, RGB),
            (800, 600, 3200, 32, 0, RGB),
            (800, 600, 3200, 32, 1, [(8, 0); 3]),
            (800, 600, 3200, 32, 1, [(8, 25), (8, 8), (8, 0)]),
            (0, 600, 3200, 32, 1, RGB),
        ] {
            assert_eq!(validate(w, h, p, b, m, masks), None);
        }
    }
    #[test]
    fn exact_span_bounds() {
        assert!(span(800, 600, 799, 599, 1));
        assert!(!span(800, 600, 799, 599, 2));
        assert!(!span(800, 600, 0, 600, 1));
        assert!(!span(800, 600, u64::MAX, 0, 2));
        assert!(!span(4096, 600, 0, 0, 1025));
        assert!(!span(800, 600, 0, 0, 0));
    }
}
