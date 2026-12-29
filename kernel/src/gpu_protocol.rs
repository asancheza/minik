//! Wire subset verified against Linux v6.12 virtio_gpu.h and UTM virgl_protocol.h.
//! See docs/minikwm.md for source versions and license notices.
pub const MAX_DIMENSION: u64 = 2560;
pub const FORMAT: u32 = 1; // VIRGL_FORMAT_B8G8R8A8_UNORM
pub const OUTPUT: u32 = 1;
pub const CONTEXT: u32 = 1;
pub const VERTICES: u32 = 2;
pub const VERTEX_BYTES: u64 = 128;

// Ring 0 must not perform FP arithmetic with the caller's MXCSR (which may
// unmask precision exceptions). Encode bounded IEEE-754 ratios using integers.
fn fraction(numerator: i32, denominator: u32) -> u32 {
    assert!(numerator.unsigned_abs() <= 5120 && (1..=2560).contains(&denominator));
    if numerator == 0 {
        return 0;
    }
    let sign = u32::from(numerator < 0) << 31;
    let n = u64::from(numerator.unsigned_abs());
    let d = u64::from(denominator);
    let mut exponent = n.ilog2() as i32 - d.ilog2() as i32;
    if if exponent >= 0 {
        n < d << exponent
    } else {
        n << -exponent < d
    } {
        exponent -= 1;
    }
    let scaled = n << (23 - exponent);
    let mut significand = scaled / d;
    let remainder = scaled % d;
    if remainder * 2 > d || remainder * 2 == d && significand & 1 != 0 {
        significand += 1;
    }
    if significand == 1 << 24 {
        significand >>= 1;
        exponent += 1;
    }
    sign | ((127 + exponent) as u32) << 23 | (significand as u32 & 0x7fffff)
}

pub fn bytes(width: u64, height: u64) -> Option<u64> {
    if width == 0 || height == 0 || width > MAX_DIMENSION || height > MAX_DIMENSION {
        return None;
    }
    width.checked_mul(height)?.checked_mul(4)
}

pub fn rect(w: u64, h: u64, x: u64, y: u64, width: u64, height: u64) -> bool {
    width != 0
        && height != 0
        && x.checked_add(width).is_some_and(|end| end <= w)
        && y.checked_add(height).is_some_and(|end| end <= h)
}

/// A command stream never contains user-provided opcodes.
pub struct Stream {
    pub words: [u32; 1024],
    pub len: usize,
}

impl Stream {
    pub fn new() -> Self {
        Self {
            words: [0; 1024],
            len: 0,
        }
    }

    fn command(&mut self, cmd: u32, object: u32, payload: &[u32]) {
        let end = self.len + 1 + payload.len();
        assert!(end <= self.words.len());
        self.words[self.len] = cmd | object << 8 | (payload.len() as u32) << 16;
        self.words[self.len + 1..end].copy_from_slice(payload);
        self.len = end;
    }

    pub fn clear(&mut self, rgb: u32) {
        self.clear_texture(OUTPUT, rgb, true);
    }

    pub fn clear_texture(&mut self, handle: u32, rgb: u32, opaque: bool) {
        // Surface handle 1 references the lease's output texture, level/layer 0.
        self.command(1, 8, &[1, handle, FORMAT, 0, 0]);
        self.command(5, 0, &[1, 0, 1]);
        let component = |shift: u32| fraction(((rgb >> shift) & 255) as i32, 255);
        self.command(
            7,
            0,
            &[
                4,
                component(16),
                component(8),
                component(0),
                if opaque { 0x3f800000 } else { 0 },
                0,
                0,
                0,
            ],
        );
    }

    pub fn end_frame(&mut self) {
        self.command(5, 0, &[0, 0]);
        self.command(3, 8, &[1]);
    }

    fn shader(&mut self, handle: u32, kind: u32, text: &[u8]) {
        let mut payload = [0u32; 128];
        let words = (text.len() + 1).div_ceil(4);
        assert!(5 + words <= payload.len());
        payload[..5].copy_from_slice(&[handle, kind, (text.len() + 1) as u32, 128, 0]);
        for (index, byte) in text.iter().enumerate() {
            payload[5 + index / 4] |= u32::from(*byte) << (index % 4 * 8);
        }
        self.command(1, 4, &payload[..5 + words]);
    }

    pub fn pipeline(&mut self) {
        self.shader(7, 0, b"VERT\nDCL IN[0]\nDCL IN[1]\nDCL OUT[0], POSITION\nDCL OUT[1], GENERIC[0]\nMOV OUT[0], IN[0]\nMOV OUT[1], IN[1]\nEND\n");
        self.shader(8, 1, b"FRAG\nDCL IN[0], GENERIC[0], LINEAR\nDCL OUT[0], COLOR\nDCL SAMP[0]\nDCL SVIEW[0], 2D, FLOAT\nTEX OUT[0], IN[0], SAMP[0], 2D\nEND\n");
        let mut blend = [0u32; 11];
        blend[0] = 2;
        blend[3] = 15 << 27;
        self.command(1, 1, &blend);
        blend[0] = 3;
        // RGB: SRC_ALPHA, INV_SRC_ALPHA. Alpha: ONE, INV_SRC_ALPHA.
        blend[3] |= 1 | 3 << 4 | 0x13 << 9 | 1 << 17 | 0x13 << 22;
        self.command(1, 1, &blend);
        self.command(
            1,
            2,
            &[4, 1 << 1 | 1 << 29, 0x3f800000, 0, 0, 0x3f800000, 0, 0, 0],
        );
        self.command(1, 3, &[5, 0, 0, 0, 0]);
        // Two RGBA32_FLOAT vertex attributes in a 32-byte interleaved vertex.
        self.command(1, 5, &[6, 0, 0, 0, 31, 16, 0, 0, 31]);
        // Clamp-to-edge, nearest sampling, no mipmaps.
        self.command(
            1,
            7,
            &[9, 2 | 2 << 3 | 2 << 6 | 2 << 11, 0, 0, 0, 0, 0, 0, 0],
        );
    }

    pub fn quad(
        &mut self,
        handle: u32,
        texture: [u32; 2],
        output: [u32; 2],
        src: [u32; 4],
        dst: [u32; 4],
        alpha: bool,
    ) {
        let x = |value: u32| fraction(value as i32 * 2 - output[0] as i32, output[0]);
        let y = |value: u32| fraction(output[1] as i32 - value as i32 * 2, output[1]);
        let u = |value: u32| fraction(value as i32, texture[0]);
        let v = |value: u32| fraction(texture[1] as i32 - value as i32, texture[1]);
        let positions = [
            (dst[0], dst[1], src[0], src[1]),
            (dst[0], dst[1] + dst[3], src[0], src[1] + src[3]),
            (dst[0] + dst[2], dst[1], src[0] + src[2], src[1]),
            (
                dst[0] + dst[2],
                dst[1] + dst[3],
                src[0] + src[2],
                src[1] + src[3],
            ),
        ];
        let mut vertices = [0u32; 32];
        for (index, (px, py, tx, ty)) in positions.into_iter().enumerate() {
            let values = [x(px), y(py), 0, 0x3f800000, u(tx), v(ty), 0, 0x3f800000];
            for (component, value) in values.into_iter().enumerate() {
                vertices[index * 8 + component] = value;
            }
        }
        // Buffer inline writes use byte dimensions, unlike texture writes.
        self.command(9, 0, &[VERTICES, 0, 2, 128, 0, 0, 0, 0, 128, 1, 1]);
        self.words[self.len - 12] += 32 << 16;
        self.words[self.len..self.len + 32].copy_from_slice(&vertices);
        self.len += 32;
        self.command(
            4,
            0,
            &[
                0,
                fraction(output[0] as i32, 2),
                fraction(output[1] as i32, 2),
                0x3f800000,
                fraction(output[0] as i32, 2),
                fraction(output[1] as i32, 2),
                0,
            ],
        );
        self.command(2, 1, &[if alpha { 3 } else { 2 }]);
        self.command(2, 2, &[4]);
        self.command(2, 3, &[5]);
        self.command(2, 5, &[6]);
        self.command(31, 0, &[7, 0]);
        self.command(31, 0, &[8, 1]);
        self.command(6, 0, &[32, 0, VERTICES]);
        self.command(11, 0, &[0]);
        self.command(
            1,
            6,
            &[
                11,
                handle,
                FORMAT | 2 << 24,
                0,
                0,
                0 | 1 << 3 | 2 << 6 | 3 << 9,
            ],
        );
        self.command(10, 0, &[1, 0, 11]);
        self.command(18, 0, &[1, 0, 9]);
        self.command(8, 0, &[0, 4, 5, 0, 1, 0, 0, 0, 0, 0, 3, 0]);
        self.command(10, 0, &[1, 0, 0]);
        self.command(3, 6, &[11]);
    }

    pub fn upload(&mut self, handle: u32, width: u32, x: u32, y: u32, pixels: &[u32]) {
        // RESOURCE_INLINE_WRITE: level 0, PIPE_MAP_WRITE, tightly packed row.
        self.command(
            9,
            0,
            &[
                handle,
                0,
                2,
                width * 4,
                0,
                x,
                y,
                0,
                pixels.len() as u32,
                1,
                1,
            ],
        );
        let header = self.len - 12;
        self.words[header] += (pixels.len() as u32) << 16;
        let end = self.len + pixels.len();
        assert!(end <= self.words.len());
        self.words[self.len..end].copy_from_slice(pixels);
        self.len = end;
    }

    pub fn upload_block(
        &mut self, handle: u32, x: u32, y: u32, width: u32, height: u32, pixels: &[u32],
    ) {
        assert_eq!(pixels.len(), width as usize * height as usize);
        self.command(9, 0, &[handle, 0, 2, width * 4, 0, x, y, 0, width, height, 1]);
        let header = self.len - 12;
        self.words[header] += (pixels.len() as u32) << 16;
        let end = self.len + pixels.len();
        assert!(end <= self.words.len());
        self.words[self.len..end].copy_from_slice(pixels);
        self.len = end;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rectangular_upload_encodes_rows_and_tight_stride() {
        let pixels = [0xff123456; 960];
        let mut stream = Stream::new();
        stream.upload_block(7, 11, 13, 120, 8, &pixels);
        assert_eq!(stream.words[0], 9 | (971 << 16));
        assert_eq!(&stream.words[1..12], &[7, 0, 2, 480, 0, 11, 13, 0, 120, 8, 1]);
        assert_eq!(stream.len, 972);
        assert_eq!(&stream.words[12..stream.len], &pixels);
    }
    #[test]
    fn ratios_do_not_need_kernel_fp_state() {
        for denominator in [1, 2, 255, 2560] {
            for numerator in [-2560, -255, -1, 0, 1, 127, 255, 2559, 2560] {
                assert_eq!(
                    fraction(numerator, denominator),
                    (numerator as f32 / denominator as f32).to_bits()
                );
            }
        }
    }
    #[test]
    fn dimensions_and_overflow() {
        assert_eq!(bytes(2560, 1600), Some(16_384_000));
        assert_eq!(bytes(2561, 1600), None);
        assert_eq!(bytes(0, 1), None);
        assert_eq!(bytes(u64::MAX, 2), None);
        assert!(!rect(100, 100, u64::MAX, 0, 2, 1));
        assert!(!rect(100, 100, 99, 0, 2, 1));
        assert!(rect(100, 100, 99, 99, 1, 1));
    }
    #[test]
    fn textured_alpha_packet() {
        let mut s = Stream::new();
        s.quad(
            7,
            [64, 64],
            [1280, 800],
            [0, 0, 64, 64],
            [32, 32, 128, 128],
            true,
        );
        let mut at = 0;
        let mut blend = false;
        let mut draw = false;
        while at < s.len {
            let header = s.words[at];
            if header & 65535 == 2 | 1 << 8 {
                blend = s.words[at + 1] == 3;
            }
            if header & 255 == 8 {
                draw = true;
                assert_eq!(&s.words[at + 1..at + 6], &[0, 4, 5, 0, 1]);
            }
            at += 1 + (header >> 16) as usize;
        }
        assert_eq!(at, s.len);
        assert!(blend && draw);
    }
    #[test]
    fn bounded_inline_upload_and_frame() {
        let mut s = Stream::new();
        s.upload(2, 960, 0, 3, &[0x80402010; 960]);
        assert_eq!(s.len, 972);
        assert_eq!(s.words[0], 9 | 971 << 16);
        assert_eq!(s.words[9], 960);
        assert_eq!(s.words[12], 0x80402010);
        let mut frame = Stream::new();
        frame.pipeline();
        assert!(frame.len < 1020);
        let mut clear = Stream::new();
        clear.clear(0x123456);
        clear.end_frame();
        assert_eq!(clear.len, 24);
        assert_eq!(clear.words[11], 4);
    }
}
