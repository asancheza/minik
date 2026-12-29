//! Read-only, bounded uncompressed Windows BMP sampling; no full decoded image.
pub const INPUT_LIMIT: usize = 512 * 1024;
pub const PIXEL_LIMIT: usize = 512 * 1024;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Error {
    Unsupported,
    Corrupt,
    Oversize,
}

#[derive(Clone, Copy, Debug)]
pub struct Bitmap {
    pub width: usize,
    pub height: usize,
    offset: usize,
    stride: usize,
    bytes_per_pixel: usize,
    top_down: bool,
}
fn word(data: &[u8], at: usize) -> Result<u32, Error> {
    let bytes = data.get(at..at + 4).ok_or(Error::Corrupt)?;
    Ok(u32::from_le_bytes(bytes.try_into().unwrap()))
}
impl Bitmap {
    pub fn parse(data: &[u8]) -> Result<Self, Error> {
        if data.len() > INPUT_LIMIT {
            return Err(Error::Oversize);
        }
        if data.get(..2) != Some(b"BM") {
            return Err(Error::Unsupported);
        }
        let declared = word(data, 2)? as usize;
        let offset = word(data, 10)? as usize;
        let header = word(data, 14)? as usize;
        if header < 40 {
            return Err(Error::Unsupported);
        }
        let end_header = 14usize.checked_add(header).ok_or(Error::Corrupt)?;
        if end_header > data.len() || offset < end_header || declared != data.len() {
            return Err(Error::Corrupt);
        }
        let width = word(data, 18)? as i32;
        let height = word(data, 22)? as i32;
        if width <= 0 || height == 0 || height == i32::MIN {
            return Err(Error::Corrupt);
        }
        if data.get(26..28) != Some(&[1, 0]) {
            return Err(Error::Corrupt);
        }
        let bytes_per_pixel = match data.get(28..30) {
            Some([24, 0]) => 3,
            Some([32, 0]) => 4,
            _ => return Err(Error::Unsupported),
        };
        if word(data, 30)? != 0 {
            return Err(Error::Unsupported);
        }
        let w = width as usize;
        let h = height.unsigned_abs() as usize;
        if w > 2048 || h > 2048 || w.checked_mul(h).ok_or(Error::Oversize)? > PIXEL_LIMIT {
            return Err(Error::Oversize);
        }
        let stride = (w * bytes_per_pixel + 3) & !3;
        let end = offset.checked_add(stride * h).ok_or(Error::Corrupt)?;
        if end > data.len() {
            return Err(Error::Corrupt);
        }
        Ok(Self {
            width: w,
            height: h,
            offset,
            stride,
            bytes_per_pixel,
            top_down: height < 0,
        })
    }
    pub fn pixel(&self, data: &[u8], x: usize, y: usize) -> Option<u32> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let y = if self.top_down {
            y
        } else {
            self.height - 1 - y
        };
        let at = self.offset + y * self.stride + x * self.bytes_per_pixel;
        let rgb = data.get(at..at + 3)?;
        Some((rgb[2] as u32) << 16 | (rgb[1] as u32) << 8 | rgb[0] as u32)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    fn fixture(bits: u8, height: i32) -> std::vec::Vec<u8> {
        let mut data = std::vec![0; 54 + 8 * 2];
        data[..2].copy_from_slice(b"BM");
        data[2..6].copy_from_slice(&70u32.to_le_bytes());
        data[10..14].copy_from_slice(&54u32.to_le_bytes());
        data[14..18].copy_from_slice(&40u32.to_le_bytes());
        data[18..22].copy_from_slice(&2i32.to_le_bytes());
        data[22..26].copy_from_slice(&height.to_le_bytes());
        data[26] = 1;
        data[28] = bits;
        data[54..57].copy_from_slice(&[30, 20, 10]);
        data[62..65].copy_from_slice(&[60, 50, 40]);
        data
    }
    #[test]
    fn samples_padded_bottom_up_and_top_down_without_alpha() {
        for bits in [24, 32] {
            for height in [2, -2] {
                let data = fixture(bits, height);
                let image = Bitmap::parse(&data).unwrap();
                assert_eq!(
                    image.pixel(&data, 0, if height > 0 { 1 } else { 0 }),
                    Some(0x0a141e)
                );
                assert_eq!(
                    image.pixel(&data, 0, if height > 0 { 0 } else { 1 }),
                    Some(0x28323c)
                );
                assert_eq!(image.pixel(&data, 2, 0), None);
            }
        }
    }
    #[test]
    fn rejects_truncation_offsets_compression_and_dimensions() {
        let data = fixture(24, 2);
        for end in 0..data.len() {
            assert!(Bitmap::parse(&data[..end]).is_err());
        }
        for (at, value, expected) in [
            (10, 12u32, Error::Corrupt),
            (30, 1, Error::Unsupported),
            (18, 2049, Error::Oversize),
            (22, 0, Error::Corrupt),
            (22, 0x80000000, Error::Corrupt),
        ] {
            let mut bad = data.clone();
            bad[at..at + 4].copy_from_slice(&value.to_le_bytes());
            assert_eq!(Bitmap::parse(&bad).unwrap_err(), expected);
        }
        assert_eq!(Bitmap::parse(b"\x89PNG").unwrap_err(), Error::Unsupported);
    }

    #[test]
    fn distributed_landscapes_fit_the_current_shared_decoder() {
        use crate::image::{self, Size};
        let fixtures: [(&[u8], u32, u32); 6] = [
            (include_bytes!("../photos/01-moraine-lake.png"), 480, 256),
            (
                include_bytes!("../photos/02-skogafoss-waterfall.png"),
                480,
                256,
            ),
            (include_bytes!("../photos/03-myvatn-aurora.png"), 443, 295),
            (
                include_bytes!("../photos/04-litli-hrutur-volcano.png"),
                443,
                295,
            ),
            (include_bytes!("../photos/05-dyrholaey-coast.png"), 443, 295),
            (include_bytes!("../photos/06-deadvlei-dunes.png"), 443, 295),
        ];
        let mut scratch = std::vec![0; image::SCRATCH];
        let mut pixels = std::vec![0; 192 * 128 * 4];
        for (input, width, height) in fixtures {
            assert!(input.len() <= image::INPUT && input.len() <= INPUT_LIMIT);
            let natural = Size { width, height };
            assert!(natural.pixels().is_ok());
            pixels.fill(0);
            let decoded = image::decode(
                input,
                &mut scratch,
                &mut pixels,
                Size {
                    width: 192,
                    height: 128,
                },
            )
            .unwrap();
            assert_eq!(decoded.natural, natural);
            assert!(decoded.raster.width <= 192 && decoded.raster.height <= 128);
            assert!(pixels.chunks_exact(4).any(|pixel| pixel[..3] != [0, 0, 0]));
        }
    }
}
