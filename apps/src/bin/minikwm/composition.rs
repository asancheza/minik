/// Straight-alpha source-over. Opaque destinations retain the CPU renderer's
/// exact rounding; transparent surfaces must not darken their RGB twice.
pub fn over(background: u32, foreground: u32, alpha: u8) -> u32 {
    let source = u32::from(alpha);
    let destination = background >> 24;
    let weight = source * 255 + destination * (255 - source);
    if weight == 0 {
        return 0;
    }
    let channel = |shift: u32| -> u32 {
        let a = (foreground >> shift) & 255;
        let b = (background >> shift) & 255;
        (a * source * 255 + b * destination * (255 - source) + weight / 2) / weight
    };
    ((weight + 127) / 255) << 24 | channel(16) << 16 | channel(8) << 8 | channel(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transparent_surfaces_keep_straight_rgb_and_accumulate_coverage() {
        assert_eq!(over(0, 0xabcdef, 128), 0x80abcdef);
        assert_eq!(over(0x80abcdef, 0x123456, 0), 0x80abcdef);
        assert_eq!(over(0x80abcdef, 0x123456, 255), 0xff123456);
        assert_eq!(over(over(0, 0, 24), 0, 24) >> 24, 46);
        assert_eq!(over(0, 0xffffff, 0), 0);
    }
    #[test]
    fn opaque_cpu_rounding_is_unchanged() {
        for background in [0, 0xffffff, 0x246abd] {
            for foreground in [0, 0xffffff, 0xf0a418] {
                for alpha in 0..=255u32 {
                    let channel = |shift: u32| -> u32 {
                        (((background >> shift) & 255) * (255 - alpha)
                            + ((foreground >> shift) & 255) * alpha
                            + 127)
                            / 255
                    };
                    assert_eq!(
                        over(background | 0xff000000, foreground, alpha as u8),
                        0xff000000 | channel(16) << 16 | channel(8) << 8 | channel(0)
                    );
                }
            }
        }
    }
}
