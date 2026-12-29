//! Bounded image decoding and source selection; no URL can access a local file.
use core::sync::atomic::{AtomicBool, Ordering};
#[path = "image/svg.rs"]
#[cfg(not(feature = "image-core-only"))]
pub mod svg;

pub const PIXELS: usize = 128 * 1024;
pub const INPUT: usize = 256 * 1024;
pub const SCRATCH: usize = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Format,
    Capacity,
    Busy,
    Source,
    Media,
}
impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::Format => "invalid or unsupported image (JPEG/PNG/GIF first frame)",
            Self::Capacity => "image memory or input budget exceeded",
            Self::Busy => "image decoder busy",
            Self::Source => "invalid image source candidate",
            Self::Media => "unsupported picture media condition",
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub width: u32,
    pub height: u32,
}
impl Size {
    pub fn pixels(self) -> Result<usize, Error> {
        let n = (self.width as usize)
            .checked_mul(self.height as usize)
            .ok_or(Error::Capacity)?;
        if n == 0 || n > PIXELS {
            return Err(Error::Capacity);
        }
        Ok(n)
    }
    /// Fit a raster into the fixed cache budget while preserving its ratio.
    pub fn bounded(self) -> Result<Self, Error> {
        self.bounded_to(PIXELS)
    }
    pub fn bounded_to(self, limit: usize) -> Result<Self, Error> {
        if self.width == 0 || self.height == 0 || self.width > 16384 || self.height > 16384 {
            return Err(Error::Capacity);
        }
        if limit == 0 || limit > PIXELS {
            return Err(Error::Capacity);
        }
        if self.width as u64 * self.height as u64 <= limit as u64 {
            return Ok(self);
        }
        let landscape = self.width >= self.height;
        let (long, short) = if landscape {
            (self.width, self.height)
        } else {
            (self.height, self.width)
        };
        let mut low = 1;
        let mut high = long;
        while low < high {
            let candidate = low + (high - low).div_ceil(2);
            let other = (u64::from(candidate) * u64::from(short)).div_ceil(u64::from(long));
            if u64::from(candidate) * other <= limit as u64 {
                low = candidate;
            } else {
                high = candidate - 1;
            }
        }
        let other = (u64::from(low) * u64::from(short)).div_ceil(u64::from(long)) as u32;
        Ok(if landscape {
            Self { width: low, height: other }
        } else {
            Self { width: other, height: low }
        })
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Decoded {
    pub natural: Size,
    pub raster: Size,
}
static LOCK: AtomicBool = AtomicBool::new(false);
#[cfg(test)]
extern crate std;
#[cfg(test)]
pub(crate) static DECODE_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
struct Guard;
impl Drop for Guard {
    fn drop(&mut self) {
        LOCK.store(false, Ordering::Release);
    }
}
unsafe extern "C" {
    fn minik_image_decode565(
        input: *const u8,
        length: usize,
        scratch: *mut u8,
        capacity: usize,
        pixels: *mut u8,
        width: u32,
        height: u32,
        natural_width: *mut u32,
        natural_height: *mut u32,
    ) -> i32;
    fn minik_image_decode(
        input: *const u8,
        length: usize,
        scratch: *mut u8,
        capacity: usize,
        rgba: *mut u8,
        width: u32,
        height: u32,
        natural_width: *mut u32,
        natural_height: *mut u32,
    ) -> i32;
}
pub fn decode(
    input: &[u8],
    scratch: &mut [u8],
    output: &mut [u8],
    size: Size,
) -> Result<Decoded, Error> {
    if input.len() > INPUT || scratch.len() > SCRATCH || size.pixels()? * 4 > output.len() {
        return Err(Error::Capacity);
    }
    if LOCK
        .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        return Err(Error::Busy);
    }
    let _guard = Guard;
    let mut natural = Size {
        width: 0,
        height: 0,
    };
    let result = unsafe {
        minik_image_decode(
            input.as_ptr(),
            input.len(),
            scratch.as_mut_ptr(),
            scratch.len(),
            output.as_mut_ptr(),
            size.width,
            size.height,
            &mut natural.width,
            &mut natural.height,
        )
    };
    match result {
        1 => Ok(Decoded {
            natural,
            raster: size,
        }),
        -2 => Err(Error::Capacity),
        _ => Err(Error::Format),
    }
}

/// Opaque JPEG/PNG output, little-endian RGB565, same bounded decoder and lock.
pub fn decode565(
    input: &[u8],
    scratch: &mut [u8],
    output: &mut [u8],
    size: Size,
) -> Result<Decoded, Error> {
    if input.len() > INPUT
        || scratch.len() > SCRATCH
        || size.width > 640
        || size.pixels()? * 2 > output.len()
    {
        return Err(Error::Capacity);
    }
    if LOCK
        .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        return Err(Error::Busy);
    }
    let _guard = Guard;
    let mut natural = Size {
        width: 0,
        height: 0,
    };
    let result = unsafe {
        minik_image_decode565(
            input.as_ptr(),
            input.len(),
            scratch.as_mut_ptr(),
            scratch.len(),
            output.as_mut_ptr(),
            size.width,
            size.height,
            &mut natural.width,
            &mut natural.height,
        )
    };
    match result {
        1 => Ok(Decoded {
            natural,
            raster: size,
        }),
        -2 => Err(Error::Capacity),
        _ => Err(Error::Format),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    Fill,
    Contain,
    Cover,
    None,
    ScaleDown,
}
pub struct Rgba<'a> {
    pixels: &'a [u8],
    size: Size,
}
impl<'a> Rgba<'a> {
    pub fn new(pixels: &'a [u8], size: Size) -> Result<Self, Error> {
        if size.pixels()? * 4 > pixels.len() {
            return Err(Error::Capacity);
        }
        Ok(Self { pixels, size })
    }
    pub fn sample(&self, source: Size, target: Size, x: u32, y: u32, fit: Fit) -> Option<[u8; 4]> {
        let (sx, sy) = sample(source, target, x, y, fit)?;
        fn coordinate(position: u32, raster: u32, source: u32) -> (usize, usize, u64) {
            let numerator = (u64::from(position) * 2 + 1) * u64::from(raster);
            let denominator = u64::from(source) * 2;
            let scaled = (numerator / denominator * 65536
                + numerator % denominator * 65536 / denominator)
                .saturating_sub(32768)
                .min(u64::from(raster - 1) * 65536);
            let first = (scaled / 65536) as usize;
            (first, (first + 1).min(raster as usize - 1), scaled % 65536)
        }
        let (x0, x1, fx) = coordinate(sx, self.size.width, source.width);
        let (y0, y1, fy) = coordinate(sy, self.size.height, source.height);
        let points = [
            (x0, y0, (65536 - fx) * (65536 - fy)),
            (x1, y0, fx * (65536 - fy)),
            (x0, y1, (65536 - fx) * fy),
            (x1, y1, fx * fy),
        ];
        let mut alpha = 0;
        let mut channels = [0u64; 3];
        for (x, y, weight) in points {
            let at = (y * self.size.width as usize + x) * 4;
            let a = u64::from(self.pixels[at + 3]) * weight;
            alpha += a;
            for (channel, sum) in channels.iter_mut().enumerate() {
                *sum += u64::from(self.pixels[at + channel]) * a;
            }
        }
        let mut color = [0; 4];
        if alpha > 0 {
            for (channel, sum) in channels.into_iter().enumerate() {
                color[channel] = ((sum + alpha / 2) / alpha) as u8;
            }
            color[3] = ((alpha + (1 << 31)) >> 32) as u8;
        }
        Some(color)
    }
}
/// Integer object-fit mapping in shared logical coordinates, centered by default.
pub fn sample(size: Size, box_size: Size, x: u32, y: u32, fit: Fit) -> Option<(u32, u32)> {
    if x >= box_size.width || y >= box_size.height || size.width == 0 || size.height == 0 {
        return None;
    }
    let (w, h) = match fit {
        Fit::Fill => (box_size.width as u64, box_size.height as u64),
        Fit::None => (size.width as u64, size.height as u64),
        _ => {
            let wide = box_size.width as u64 * size.height as u64
                >= box_size.height as u64 * size.width as u64;
            let width_based = if fit == Fit::Cover { wide } else { !wide };
            let (w, h) = if width_based {
                (
                    box_size.width as u64,
                    box_size.width as u64 * size.height as u64 / size.width as u64,
                )
            } else {
                (
                    box_size.height as u64 * size.width as u64 / size.height as u64,
                    box_size.height as u64,
                )
            };
            if fit == Fit::ScaleDown && w >= size.width as u64 && h >= size.height as u64 {
                (size.width as u64, size.height as u64)
            } else {
                (w.max(1), h.max(1))
            }
        }
    };
    let dx = x as i64 - (box_size.width as i64 - w as i64) / 2;
    let dy = y as i64 - (box_size.height as i64 - h as i64) / 2;
    if dx < 0 || dy < 0 || dx >= w as i64 || dy >= h as i64 {
        return None;
    }
    Some((
        (dx as u64 * size.width as u64 / w) as u32,
        (dy as u64 * size.height as u64 / h) as u32,
    ))
}

/// The native URL resolver enforces the same policy again before fetching.
pub fn network_source(source: &str) -> bool {
    !source.is_empty()
        && source.bytes().all(|b| (0x21..=0x7e).contains(&b))
        && (!source
            .split(['/', '?', '#'])
            .next()
            .unwrap_or("")
            .contains(':')
            || source
                .get(..7)
                .is_some_and(|s| s.eq_ignore_ascii_case("http://"))
            || source
                .get(..8)
                .is_some_and(|s| s.eq_ignore_ascii_case("https://")))
}

pub fn media_matches(media: &str, viewport: u32) -> Result<bool, Error> {
    media_matches_size(media, viewport, 0)
}
pub fn media_matches_size(media: &str, width: u32, height: u32) -> Result<bool, Error> {
    let media = media.trim();
    if media.is_empty() || media == "all" || media == "screen" {
        return Ok(true);
    }
    let media = media.strip_prefix("screen and ").unwrap_or(media);
    let mut matches = true;
    for (index, condition) in media.split(" and ").enumerate() {
        if index >= 16 {
            return Err(Error::Media);
        }
        let inner = condition
            .trim()
            .strip_prefix('(')
            .and_then(|s| s.strip_suffix(')'))
            .ok_or(Error::Media)?;
        let (key, value) = inner.split_once(':').ok_or(Error::Media)?;
        let value = value
            .trim()
            .strip_suffix("px")
            .ok_or(Error::Media)?
            .trim()
            .parse::<u32>()
            .map_err(|_| Error::Media)?;
        matches &= match key.trim() {
            "max-width" => width <= value,
            "min-width" => width >= value,
            "max-height" => height <= value,
            "min-height" => height >= value,
            _ => return Err(Error::Media),
        };
    }
    Ok(matches)
}

/// Supported sizes are fixed px or vw slots, optionally width-media guarded.
pub fn slot_width(sizes: &str, viewport: u32, fallback: u32) -> Result<u32, Error> {
    if sizes.trim().is_empty() {
        return Ok(fallback.max(1));
    }
    for part in sizes.split(',').take(32) {
        let part = part.trim();
        let value = if part.starts_with('(') {
            let end = part.rfind(')').ok_or(Error::Source)?;
            if !media_matches(&part[..=end], viewport)? {
                continue;
            }
            part[end + 1..].trim()
        } else {
            part
        };
        if let Some(px) = value.strip_suffix("px") {
            return px
                .trim()
                .parse::<u32>()
                .ok()
                .filter(|v| *v > 0 && *v <= 16384)
                .ok_or(Error::Source);
        }
        if let Some(vw) = value.strip_suffix("vw") {
            let vw = vw
                .trim()
                .parse::<u32>()
                .ok()
                .filter(|v| *v > 0 && *v <= 1000)
                .ok_or(Error::Source)?;
            return Ok((viewport.saturating_mul(vw) / 100).clamp(1, 16384));
        }
        return Err(Error::Source);
    }
    Err(Error::Source)
}

pub fn select<'a>(
    srcset: &'a str,
    fallback: &'a str,
    slot: u32,
    dpr: u32,
) -> Result<&'a str, Error> {
    Ok(select_candidate(srcset, fallback, slot, dpr)?.url)
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Candidate<'a> {
    pub url: &'a str,
    pub density: f32,
}
pub fn select_candidate<'a>(
    srcset: &'a str,
    fallback: &'a str,
    slot: u32,
    dpr: u32,
) -> Result<Candidate<'a>, Error> {
    if srcset.trim().is_empty() {
        return if network_source(fallback) {
            Ok(Candidate {
                url: fallback,
                density: 1.,
            })
        } else {
            Err(Error::Source)
        };
    }
    let mut best = None;
    let mut largest = None;
    let mut mode = 0;
    let mut count = 0;
    let mut explicit_one = false;
    for part in srcset.split(',') {
        count += 1;
        if count > 32 {
            return Err(Error::Source);
        }
        let mut words = part.split_whitespace();
        let url = words.next().ok_or(Error::Source)?;
        if !network_source(url) {
            return Err(Error::Source);
        }
        let descriptor = words.next().unwrap_or("1x");
        if words.next().is_some() {
            return Err(Error::Source);
        }
        let (kind, number) = if let Some(w) = descriptor.strip_suffix('w') {
            (
                1,
                w.parse::<u32>()
                    .ok()
                    .filter(|n| *n > 0 && *n <= 32768)
                    .ok_or(Error::Source)?,
            )
        } else if let Some(x) = descriptor.strip_suffix('x') {
            let x = x.parse::<f32>().map_err(|_| Error::Source)?;
            if !x.is_finite() || !(0.01..=16.).contains(&x) {
                return Err(Error::Source);
            }
            (2, (x * 1000.) as u32)
        } else {
            return Err(Error::Source);
        };
        if mode != 0 && mode != kind {
            return Err(Error::Source);
        }
        mode = kind;
        explicit_one |= kind == 2 && number == 1000;
        let target = if kind == 1 {
            slot.saturating_mul(dpr.clamp(1, 4))
        } else {
            1000 * dpr.clamp(1, 4)
        };
        let candidate = Candidate {
            url,
            density: if kind == 1 {
                number as f32 / slot.max(1) as f32
            } else {
                number as f32 / 1000.
            },
        };
        if largest.is_none_or(|(_, n)| number > n) {
            largest = Some((candidate, number));
        }
        if number >= target && best.is_none_or(|(_, n)| number < n) {
            best = Some((candidate, number));
        }
    }
    if mode == 2 && !explicit_one && network_source(fallback) {
        let candidate = Candidate { url: fallback, density: 1. };
        if largest.is_none_or(|(_, n)| 1000 > n) {
            largest = Some((candidate, 1000));
        }
        if dpr.clamp(1, 4) == 1 && best.is_none_or(|(_, n)| 1000 < n) {
            best = Some((candidate, 1000));
        }
    }
    best.or(largest)
        .map(|(candidate, _)| candidate)
        .ok_or(Error::Source)
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use super::DECODE_TEST_LOCK as DECODE_LOCK;
    #[test]
    fn responsive_candidates_use_slot_and_real_dpr() {
        assert_eq!(select("one 1x, two 2x", "", 800, 1), Ok("one"));
        assert_eq!(select("one 1x, two 2x", "", 800, 2), Ok("two"));
        assert_eq!(select("two 2x", "one", 800, 1), Ok("one"));
        assert_eq!(select("two 2x", "one", 800, 2), Ok("two"));
        assert_eq!(select("explicit 1x, two 2x", "one", 800, 1), Ok("explicit"));
        assert_eq!(select("two 2x, explicit 1x", "one", 800, 1), Ok("explicit"));
        assert_eq!(select("small .5x", "one", 800, 2), Ok("one"));
        assert_eq!(select("large 1600w", "one", 800, 1), Ok("large"));
        assert_eq!(
            select("small 400w, medium 800w, large 1600w", "", 600, 2),
            Ok("large")
        );
        assert_eq!(
            slot_width("(max-width: 600px) 100vw, 500px", 400, 10),
            Ok(400)
        );
        assert_eq!(
            slot_width("(max-width: 600px) 100vw, 500px", 900, 10),
            Ok(500)
        );
        assert_eq!(select("a 1x,b 200w", "", 1, 1), Err(Error::Source));
        assert_eq!(
            select("file:///etc/passwd 1x", "", 1, 1),
            Err(Error::Source)
        );
        assert_eq!(
            select_candidate("one 1x, two 2x", "", 800, 2)
                .unwrap()
                .density,
            2.
        );
        assert_eq!(
            media_matches_size("(max-width:1068px) and (min-height:734px)", 1056, 500),
            Ok(false)
        );
        assert_eq!(
            media_matches_size("(max-width:1068px) and (max-height:733px)", 1056, 500),
            Ok(true)
        );
        assert!(!network_source("data:image/png;base64,AA"));
    }
    #[test]
    fn cropping_and_cache_capacity_are_real() {
        let image = Size {
            width: 400,
            height: 200,
        };
        let target = Size {
            width: 100,
            height: 100,
        };
        assert_eq!(sample(image, target, 0, 0, Fit::Cover), Some((100, 0)));
        assert_eq!(sample(image, target, 0, 0, Fit::Contain), None);
        assert_eq!(sample(image, target, 0, 25, Fit::Contain), Some((0, 0)));
        assert!(
            Size {
                width: 3008,
                height: 580
            }
            .bounded()
            .unwrap()
            .pixels()
            .unwrap()
                <= PIXELS
        );
        assert_eq!(
            Size {
                width: 0,
                height: 1
            }
            .bounded(),
            Err(Error::Capacity)
        );
    }
    #[test]
    fn decoding_errors_never_become_pixels() {
        let _decoder = DECODE_LOCK.lock().unwrap();
        let mut scratch = std::vec![0; 64 * 1024];
        let mut pixels = [0; 16];
        assert_eq!(
            decode(
                b"not an image",
                &mut scratch,
                &mut pixels,
                Size {
                    width: 2,
                    height: 2
                }
            ),
            Err(Error::Format)
        );
        assert_eq!(
            decode(
                b"",
                &mut scratch,
                &mut pixels,
                Size {
                    width: 0,
                    height: 2
                }
            ),
            Err(Error::Capacity)
        );
    }
    #[test]
    fn gif_first_frame_has_real_color_and_rejects_truncation_and_tiny_scratch() {
        let _decoder = DECODE_LOCK.lock().unwrap();
        let input = b"GIF89a\x01\x00\x01\x00\x80\x00\x00\xff\x00\x00\x00\x00\x00\x2c\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02\x44\x01\x00\x3b";
        let size = Size { width: 2, height: 2 };
        let mut scratch = std::vec![0; 64 * 1024];
        let mut output = [0; 16];
        let decoded = decode(input, &mut scratch, &mut output, size).unwrap();
        assert_eq!(decoded.natural, Size { width: 1, height: 1 });
        assert_eq!(output.as_slice(), [255, 0, 0, 255].repeat(4).as_slice());
        assert_eq!(decode(&input[..input.len() - 1], &mut scratch, &mut output, size), Err(Error::Format));
        assert_eq!(decode(input, &mut scratch[..16], &mut output, size), Err(Error::Capacity));
    }
    #[test]
    fn proportional_rasters_use_the_budget_without_power_of_two_waste() {
        let source = Size { width: 1068, height: 570 };
        let raster = source.bounded().unwrap();
        assert_eq!(raster, Size { width: 494, height: 264 });
        assert!(raster.pixels().unwrap() > PIXELS * 99 / 100);
        let weighted = source.bounded_to(121 * 1024).unwrap();
        assert!(weighted.pixels().unwrap() <= 121 * 1024);
        assert!(weighted.width > 470);
        let portrait = Size { width: 570, height: 1068 }.bounded().unwrap();
        assert_eq!(portrait, Size { width: raster.height, height: raster.width });
        assert_eq!(Size { width: 16, height: 16 }.bounded_to(1024).unwrap(), Size { width: 16, height: 16 });
        assert_eq!(source.bounded_to(0), Err(Error::Capacity));
        assert_eq!(source.bounded_to(PIXELS + 1), Err(Error::Capacity));
    }
    #[test]
    fn bilinear_raster_sampling_preserves_alpha_and_object_fit_edges() {
        let size = Size { width: 2, height: 1 };
        let source = Size { width: 4, height: 1 };
        let raster = Rgba::new(&[255, 0, 0, 255, 0, 0, 255, 255], size).unwrap();
        assert_eq!(raster.sample(source, source, 0, 0, Fit::Fill), Some([255, 0, 0, 255]));
        assert_eq!(raster.sample(source, source, 1, 0, Fit::Fill), Some([191, 0, 64, 255]));
        assert_eq!(raster.sample(source, source, 3, 0, Fit::Fill), Some([0, 0, 255, 255]));
        assert_eq!(raster.sample(source, source, 4, 0, Fit::Fill), None);
        let transparent = Rgba::new(&[255, 0, 0, 255, 0, 0, 0, 0], size).unwrap();
        assert_eq!(transparent.sample(source, source, 1, 0, Fit::Fill), Some([255, 0, 0, 191]));
        assert_eq!(Rgba::new(&[0; 4], size).err(), Some(Error::Capacity));
    }
    #[test]
    fn opaque_jpeg_png_share_decoder_with_bounded_rgb565_output() {
        let _decoder = DECODE_LOCK.lock().unwrap();
        let mut scratch = std::vec![0; 64 * 1024];
        let mut output = [0u8; 32];
        let size = Size {
            width: 4,
            height: 4,
        };
        for input in [
            include_bytes!("../image/fixtures/red.jpg").as_slice(),
            include_bytes!("../image/fixtures/red.png").as_slice(),
        ] {
            decode565(input, &mut scratch, &mut output, size).unwrap();
            let color = crate::ui::rgb565(u16::from_le_bytes([output[0], output[1]]));
            assert!((212..=228).contains(&(color >> 16)));
            assert!((24..=36).contains(&((color >> 8) & 255)));
            assert!((32..=48).contains(&(color & 255)));
            assert_eq!(
                decode565(input, &mut scratch, &mut output[..2], size),
                Err(Error::Capacity)
            );
        }
        assert_eq!(
            decode565(
                include_bytes!("../image/fixtures/transparent.png"),
                &mut scratch,
                &mut output,
                size
            ),
            Err(Error::Format)
        );
        let mut rgba = [0u8; 64];
        decode(
            include_bytes!("../image/fixtures/transparent.png"),
            &mut scratch,
            &mut rgba,
            size,
        )
        .unwrap();
        assert_eq!(rgba[3], 128);
        assert_eq!(
            decode565(
                include_bytes!("../image/fixtures/corner-alpha.png"),
                &mut scratch,
                &mut output,
                Size {
                    width: 1,
                    height: 1
                },
            ),
            Err(Error::Format)
        );
    }
    #[test]
    fn own_jpeg_and_png_decode_actual_pixels_scaled_and_bounded() {
        let _decoder = DECODE_LOCK.lock().unwrap();
        let mut scratch = std::vec![0; 256 * 1024];
        let mut output = [0; 4 * 4 * 4];
        let size = Size {
            width: 4,
            height: 4,
        };
        for input in [
            include_bytes!("../image/fixtures/red.png").as_slice(),
            include_bytes!("../image/fixtures/red.jpg").as_slice(),
        ] {
            let decoded = decode(input, &mut scratch, &mut output, size).unwrap();
            assert_eq!(
                decoded.natural,
                Size {
                    width: 16,
                    height: 16
                }
            );
            for p in output.chunks_exact(4) {
                assert!((218..=222).contains(&p[0]));
                assert!((28..=32).contains(&p[1]));
                assert!((38..=42).contains(&p[2]));
                assert_eq!(p[3], 255);
            }
            let mut corrupt = include_bytes!("../image/fixtures/red.png").to_vec();
            corrupt[45] ^= 1;
            assert_eq!(
                decode(&corrupt, &mut scratch, &mut output, size),
                Err(Error::Format)
            );
            assert_eq!(
                decode(input, &mut scratch[..16], &mut output, size),
                Err(Error::Capacity)
            );
            assert_eq!(
                decode(&input[..input.len() - 4], &mut scratch, &mut output, size),
                Err(Error::Format)
            );
        }
    }
}
