//! Disk photographs and deterministic, input-aware native Ken Burns sampling.
use crate::image::{self, Size};
use core::{fmt, ptr::NonNull};

pub const SIZE: Size = Size {
    width: 384,
    height: 240,
};
pub const THUMB: Size = Size {
    width: 96,
    height: 60,
};
const INPUT: usize = 65536;
const SCRATCH: usize = 320 * 1024;
const Q: u64 = 65536;

pub struct Photo {
    pub name: &'static str,
    pub path: &'static str,
    pub thumbnail: &'static str,
    pub credit: &'static str,
}
pub const PHOTOS: [Photo; 6] = [
    Photo {
        name: "Mount Fuji, Japan",
        path: "/data/world/fuji.jpg",
        thumbnail: "/data/world/fuji-thumb.jpg",
        credit: "Romain Guy - CC0",
    },
    Photo {
        name: "Lauterbrunnen, Alps",
        path: "/data/world/alps.jpg",
        thumbnail: "/data/world/alps-thumb.jpg",
        credit: "Keith Halstead - CC BY-SA 3.0",
    },
    Photo {
        name: "Perito Moreno, Patagonia",
        path: "/data/world/patagonia.jpg",
        thumbnail: "/data/world/patagonia-thumb.jpg",
        credit: "Luca Galuzzi - CC BY-SA 2.5",
    },
    Photo {
        name: "Selfoss, Iceland",
        path: "/data/world/iceland.jpg",
        thumbnail: "/data/world/iceland-thumb.jpg",
        credit: "Martin Falbisoner - CC BY-SA 4.0",
    },
    Photo {
        name: "Grand Canyon, Arizona",
        path: "/data/world/canyon.jpg",
        thumbnail: "/data/world/canyon-thumb.jpg",
        credit: "Chensiyuan - CC BY-SA 4.0",
    },
    Photo {
        name: "Lofoten, Norway",
        path: "/data/world/norway.jpg",
        thumbnail: "/data/world/norway-thumb.jpg",
        credit: "Tournasol7 - CC BY-SA 4.0",
    },
];
pub fn photo(choice: u8) -> Option<&'static Photo> {
    PHOTOS.get(usize::from(choice.checked_sub(3)?))
}

#[derive(Debug)]
pub enum Error {
    System(i64),
    Decode(image::Error),
    Choice,
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::System(e) => write!(f, "native image I/O/allocation error ({e})"),
            Self::Decode(e) => write!(f, "{e}"),
            Self::Choice => f.write_str("invalid photograph selection"),
        }
    }
}
struct Memory {
    pointer: NonNull<u8>,
    pages: usize,
}
#[cfg(target_os = "none")]
fn owned() -> Result<(u64, u64), Error> {
    use minik_user as os;
    let pid = unsafe { os::raw_syscall(os::SELF_PID, 0, 0, 0, 0) };
    if pid <= 0 {
        return Err(Error::System(pid));
    }
    for index in 0..16 {
        if let Some(p) = os::runtime::process_info(index).map_err(Error::System)? {
            if p.pid == pid as u64 {
                return Ok((p.pid, p.owned_frames));
            }
        }
    }
    Err(Error::System(os::NOT_FOUND))
}
#[cfg(target_os = "none")]
fn budget(pages: usize) -> Result<(), Error> {
    use minik_user as os;
    let needed = (pages + 8) as u64;
    if (os::memory::current_limit() as u64).saturating_sub(owned()?.1) < needed {
        return Err(Error::System(os::NO_MEMORY));
    }
    let mut group = os::control::group_info(0).map_err(Error::System)?;
    for _ in 0..16 {
        if group.limits.pages != 0 && group.limits.pages.saturating_sub(group.pages) < needed {
            return Err(Error::System(os::QUOTA));
        }
        if group.parent == 0 {
            return Ok(());
        }
        group = os::control::group_info(group.parent).map_err(Error::System)?;
    }
    Err(Error::System(os::INVALID))
}
#[cfg(not(target_os = "none"))]
fn budget(_pages: usize) -> Result<(), Error> {
    Ok(())
}
impl Memory {
    fn new(bytes: usize) -> Result<Self, Error> {
        let pages = bytes.div_ceil(4096);
        #[cfg(target_os = "none")]
        let pointer = minik_user::memory::reserve(pages, minik_user::VM_READ | minik_user::VM_WRITE)
            .map_err(Error::System)? as *mut u8;
        #[cfg(not(target_os = "none"))]
        let pointer = {
            extern crate std;
            unsafe {
                std::alloc::alloc_zeroed(
                    std::alloc::Layout::from_size_align(pages * 4096, 4096).unwrap(),
                )
            }
        };
        Ok(Self {
            pointer: NonNull::new(pointer).ok_or(Error::System(-1))?,
            pages,
        })
    }
    fn bytes(&self) -> &[u8] {
        unsafe { core::slice::from_raw_parts(self.pointer.as_ptr(), self.pages * 4096) }
    }
    fn bytes_mut(&mut self) -> &mut [u8] {
        unsafe { core::slice::from_raw_parts_mut(self.pointer.as_ptr(), self.pages * 4096) }
    }
}
impl Drop for Memory {
    fn drop(&mut self) {
        #[cfg(target_os = "none")]
        if let Err(e) = minik_user::memory::unmap(self.pointer.as_ptr() as u64, self.pages) {
            minik_user::eprintln!(
                "world photograph unmap: {} ({e})",
                minik_user::error_message(e)
            );
        }
        #[cfg(not(target_os = "none"))]
        {
            extern crate std;
            unsafe {
                std::alloc::dealloc(
                    self.pointer.as_ptr(),
                    std::alloc::Layout::from_size_align(self.pages * 4096, 4096).unwrap(),
                );
            }
        }
    }
}
#[cfg(target_os = "none")]
fn read(path: &str, memory: &mut Memory, capacity: usize) -> Result<usize, Error> {
    let input = minik_user::text::Input::open(Some(path)).map_err(Error::System)?;
    let mut count = 0;
    loop {
        let end = (count + 4096).min(capacity + 1);
        let n = input
            .read(&mut memory.bytes_mut()[count..end])
            .map_err(Error::System)?;
        count += n;
        if count > capacity {
            return Err(Error::Decode(image::Error::Capacity));
        }
        if n == 0 {
            return Ok(count);
        }
    }
}

pub struct Picture {
    pixels: Memory,
    pub choice: u8,
}
impl Picture {
    pub fn decode(bytes: &[u8], choice: u8) -> Result<Self, Error> {
        if photo(choice).is_none() {
            return Err(Error::Choice);
        }
        if bytes.len() > INPUT {
            return Err(Error::Decode(image::Error::Capacity));
        }
        budget((SIZE.pixels().map_err(Error::Decode)? * 2 + SCRATCH).div_ceil(4096))?;
        let mut pixels = Memory::new(SIZE.pixels().map_err(Error::Decode)? * 2)?;
        let mut scratch = Memory::new(SCRATCH)?;
        #[cfg(target_os = "none")]
        for index in 0..16 {
            if let Some(p) = minik_user::runtime::process_info(index).map_err(Error::System)? {
                if p.name.starts_with(b"minikwm") {
                    minik_user::println!(
                        "world: JPEG-reservations pid={} owned={} syscall193",
                        p.pid,
                        p.owned_frames
                    );
                }
            }
        }
        let decoded = image::decode565(bytes, scratch.bytes_mut(), pixels.bytes_mut(), SIZE);
        #[cfg(target_os = "none")]
        {
            let (pid, frames) = owned()?;
            let aggregate = minik_user::runtime::memory_info()
                .map_err(Error::System)?
                .process_owned_frames;
            minik_user::println!("world: JPEG-decoded pid={pid} owned={frames} syscall193 aggregate-owned={aggregate} syscall195");
        }
        let decoded = decoded.map_err(Error::Decode)?;
        if decoded.natural != SIZE {
            return Err(Error::Decode(image::Error::Format));
        }
        Ok(Self { pixels, choice })
    }
    #[cfg(target_os = "none")]
    pub fn load(choice: u8) -> Result<Self, Error> {
        let item = photo(choice).ok_or(Error::Choice)?;
        let mut input = Memory::new(INPUT + 1)?;
        let n = read(item.path, &mut input, INPUT)?;
        Self::decode(&input.bytes()[..n], choice)
    }
    /// One cached decoded raster; no JPEG/PNG decoding during animation frames.
    pub fn row(&self, crop: Crop, width: u32, height: u32, x: u32, y: u32, out: &mut [u32]) {
        let step = crop.width / u64::from(width);
        let mut sx = crop.x + u64::from(x) * crop.width / u64::from(width);
        let sy = crop.y + u64::from(y) * crop.height / u64::from(height);
        for pixel in out {
            *pixel = bilinear(self.pixels.bytes(), SIZE, sx, sy);
            sx += step;
        }
    }
}

pub struct Thumbnails {
    pixels: Memory,
}
impl Thumbnails {
    #[cfg(target_os = "none")]
    pub fn load() -> Result<Self, Error> {
        let length = THUMB.pixels().map_err(Error::Decode)? * 2;
        budget((length * PHOTOS.len()).div_ceil(4096) + 16 + 3)?;
        let mut pixels = Memory::new(length * PHOTOS.len())?;
        let mut input = Memory::new(8193)?;
        let mut scratch = Memory::new(65536)?;
        for (index, item) in PHOTOS.iter().enumerate() {
            let n = read(item.thumbnail, &mut input, 8192)?;
            let output = &mut pixels.bytes_mut()[index * length..(index + 1) * length];
            let decoded = image::decode565(&input.bytes()[..n], scratch.bytes_mut(), output, THUMB)
                .map_err(Error::Decode)?;
            if decoded.natural != THUMB {
                return Err(Error::Decode(image::Error::Format));
            }
        }

        #[cfg(target_os = "none")]
        {
            let (pid, frames) = owned()?;
            let aggregate = minik_user::runtime::memory_info()
                .map_err(Error::System)?
                .process_owned_frames;
            minik_user::println!("world: thumbnails-decoded pid={pid} owned={frames} syscall193 aggregate-owned={aggregate} syscall195");
        }
        Ok(Self { pixels })
    }
    pub fn pixel(&self, index: usize, x: u32, y: u32) -> u32 {
        let offset = index * THUMB.width as usize * THUMB.height as usize * 2;
        bilinear(
            &self.pixels.bytes()[offset..],
            THUMB,
            u64::from(x) * Q,
            u64::from(y) * Q,
        )
    }
}

/// A bounded 512-pixel-wide RGB565 presentation cache keeps drag paints cheap.
pub struct CachedPicture {
    pub picture: Picture,
    cache: Option<Memory>,
    width: u32,
    height: u32,
    display: Size,
    phase: u64,
}
impl CachedPicture {
    #[cfg(target_os = "none")]
    pub fn load(choice: u8, display: Size) -> Result<Self, Error> {
        let picture = Picture::load(choice)?;
        let width = 512;
        let height = (u64::from(display.height) * u64::from(width) / u64::from(display.width))
            .clamp(1, 480) as u32;
        budget((width as usize * height as usize * 2).div_ceil(4096))?;
        let cache = Memory::new(width as usize * height as usize * 2)?;
        let mut result = Self {
            picture,
            cache: Some(cache),
            width,
            height,
            display,
            phase: 0,
        };
        result.refresh(0);
        Ok(result)
    }
    pub fn refresh(&mut self, phase: u64) {
        self.phase = phase;
        let crop = Crop::new(self.display.width, self.display.height, phase);
        let mut row = [0u32; 512];
        for y in 0..self.height {
            self.picture
                .row(crop, self.width, self.height, 0, y, &mut row);
            for (x, &color) in row.iter().enumerate() {
                let value =
                    ((color >> 19) << 11 | ((color >> 10) & 63) << 5 | ((color >> 3) & 31)) as u16;
                let at = (y as usize * self.width as usize + x) * 2;
                self.cache.as_mut().expect("presentation cache").bytes_mut()[at..at + 2]
                    .copy_from_slice(&value.to_le_bytes());
            }
        }
    }
    pub fn row(&self, x: u32, y: u32, out: &mut [u32]) {
        let sy = u64::from(y) * u64::from(self.height) / u64::from(self.display.height);
        let mut direct = [0u32; 512];
        if self.cache.is_none() {
            self.picture.row(
                Crop::new(self.display.width, self.display.height, self.phase),
                self.width,
                self.height,
                0,
                sy as u32,
                &mut direct,
            );
        }
        let display_width = u64::from(self.display.width);
        let start = u64::from(x) * u64::from(self.width);
        let mut sx = start / display_width;
        let mut remainder = start % display_width;
        let advance = u64::from(self.width) / display_width;
        let fraction = u64::from(self.width) % display_width;
        for pixel in out.iter_mut() {
            let at = (sy as usize * self.width as usize + sx as usize) * 2;
            let value = if let Some(cache) = &self.cache {
                u16::from_le_bytes([cache.bytes()[at], cache.bytes()[at + 1]])
            } else {
                let color = direct[sx as usize];
                ((color >> 19) << 11 | ((color >> 10) & 63) << 5 | ((color >> 3) & 31)) as u16
            };
            *pixel = crate::ui::rgb565(value);
            sx += advance;
            remainder += fraction;
            if remainder >= display_width {
                remainder -= display_width;
                sx += 1;
            }
        }
    }
    pub fn suspend_cache(&mut self) {
        self.cache = None;
    }
    pub fn cached(&self) -> bool {
        self.cache.is_some()
    }
    pub fn restore_cache(&mut self) -> Result<(), Error> {
        if self.cache.is_none() {
            budget((self.width as usize * self.height as usize * 2).div_ceil(4096))?;
            self.cache = Some(Memory::new(self.width as usize * self.height as usize * 2)?);
            self.refresh(self.phase);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Crop {
    pub x: u64,
    pub y: u64,
    pub width: u64,
    pub height: u64,
}
impl Crop {
    pub fn new(width: u32, height: u32, phase: u64) -> Self {
        assert!(width > 0 && height > 0);
        let phase = phase.min(Q);
        let zoom = Q + 7864 * phase / Q;
        let (bw, bh) = if u64::from(width) * u64::from(SIZE.height)
            >= u64::from(height) * u64::from(SIZE.width)
        {
            (
                u64::from(SIZE.width) * Q,
                u64::from(SIZE.width) * u64::from(height) * Q / u64::from(width),
            )
        } else {
            (
                u64::from(SIZE.height) * u64::from(width) * Q / u64::from(height),
                u64::from(SIZE.height) * Q,
            )
        };
        let cw = bw * Q / zoom;
        let ch = bh * Q / zoom;
        Self {
            x: (u64::from(SIZE.width) * Q - cw) * phase / Q,
            y: (u64::from(SIZE.height) * Q - ch) * (Q - phase) / Q,
            width: cw,
            height: ch,
        }
    }
}
fn bilinear(bytes: &[u8], size: Size, x: u64, y: u64) -> u32 {
    let x = x.min(u64::from(size.width - 1) * Q);
    let y = y.min(u64::from(size.height - 1) * Q);
    let (ix, iy) = ((x / Q) as usize, (y / Q) as usize);
    let (jx, jy) = (
        (ix + 1).min(size.width as usize - 1),
        (iy + 1).min(size.height as usize - 1),
    );
    let (fx, fy) = (x % Q, y % Q);
    let source_color = |px, py| {
        let at = (py * size.width as usize + px) * 2;
        crate::ui::rgb565(u16::from_le_bytes([bytes[at], bytes[at + 1]]))
    };
    let mut color = 0;
    for channel in 0..3 {
        let sample = |px, py| u64::from((source_color(px, py) >> (16 - channel * 8)) & 255);
        let top = sample(ix, iy) * (Q - fx) + sample(jx, iy) * fx;
        let bottom = sample(ix, jy) * (Q - fx) + sample(jx, jy) * fx;
        let value = (top * (Q - fy) + bottom * fy + Q * Q / 2) / (Q * Q);
        color |= (value as u32) << (16 - channel * 8);
    }
    color
}

#[derive(Default)]
pub struct Motion {
    elapsed: u64,
    clock: Option<u64>,
    due: u64,
    resume: u64,
    interval: u64,
    pub paused: bool,
}
impl Motion {
    pub fn phase(&self) -> u64 {
        let t = self.elapsed % 120000;
        let t = if t <= 60000 { t } else { 120000 - t };
        let s = t * Q / 60000;
        s * s * (3 * Q - 2 * s) / (Q * Q)
    }
    pub fn tick(&mut self, now: u64, enabled: bool, blocked: bool) -> bool {
        let previous = self.clock.replace(now);
        if blocked {
            self.resume = now.saturating_add(1200);
        }
        self.paused = !enabled || blocked || now < self.resume;
        let Some(previous) = previous else {
            return false;
        };
        if now < previous || self.paused {
            return false;
        }
        self.elapsed = self.elapsed.saturating_add((now - previous).min(250));
        if now < self.due {
            return false;
        }
        self.due = now.saturating_add(self.interval.max(400));
        true
    }
    /// Slow expensive machines rather than queueing full-frame repaints.
    pub fn rendered(&mut self, duration: u64) {
        self.interval = duration.saturating_mul(4).clamp(400, 4000);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_six_distributed_photographs_and_thumbnails_decode_at_declared_sizes() {
        let _decoder = image::DECODE_TEST_LOCK.lock().unwrap();
        for (index, (full, thumb)) in [
            (
                include_bytes!("../assets/world-backgrounds/fuji.jpg").as_slice(),
                include_bytes!("../assets/world-backgrounds/fuji-thumb.jpg").as_slice(),
            ),
            (
                include_bytes!("../assets/world-backgrounds/alps.jpg").as_slice(),
                include_bytes!("../assets/world-backgrounds/alps-thumb.jpg").as_slice(),
            ),
            (
                include_bytes!("../assets/world-backgrounds/patagonia.jpg").as_slice(),
                include_bytes!("../assets/world-backgrounds/patagonia-thumb.jpg").as_slice(),
            ),
            (
                include_bytes!("../assets/world-backgrounds/iceland.jpg").as_slice(),
                include_bytes!("../assets/world-backgrounds/iceland-thumb.jpg").as_slice(),
            ),
            (
                include_bytes!("../assets/world-backgrounds/canyon.jpg").as_slice(),
                include_bytes!("../assets/world-backgrounds/canyon-thumb.jpg").as_slice(),
            ),
            (
                include_bytes!("../assets/world-backgrounds/norway.jpg").as_slice(),
                include_bytes!("../assets/world-backgrounds/norway-thumb.jpg").as_slice(),
            ),
        ]
        .into_iter()
        .enumerate()
        {
            assert!(full.len() <= INPUT && thumb.len() <= 8192);
            assert_eq!(
                Picture::decode(full, index as u8 + 3).unwrap().choice,
                index as u8 + 3
            );
            let mut scratch = [0u8; 65536];
            let mut output = [0u8; 96 * 60 * 2];
            let decoded = image::decode565(thumb, &mut scratch, &mut output, THUMB).unwrap();
            assert_eq!(decoded.natural, THUMB);
        }
    }
    #[test]
    fn clipped_cached_rows_sample_exactly_at_integer_and_uneven_scales() {
        let _decoder = image::DECODE_TEST_LOCK.lock().unwrap();
        let mut picture = CachedPicture {
            picture: Picture::decode(include_bytes!("../assets/world-backgrounds/fuji.jpg"), 3)
                .unwrap(),
            cache: Some(Memory::new(512 * 320 * 2).unwrap()),
            width: 512,
            height: 320,
            display: Size {
                width: 1280,
                height: 800,
            },
            phase: 0,
        };
        for (i, bytes) in picture
            .cache
            .as_mut()
            .unwrap()
            .bytes_mut()
            .chunks_exact_mut(2)
            .enumerate()
        {
            bytes.copy_from_slice(&(i as u16).to_le_bytes());
        }
        for width in [320, 640, 1280, 1281, 2560] {
            picture.display.width = width;
            for x in [0, width / 2, width - 16] {
                let mut row = [0u32; 16];
                picture.row(x, 799, &mut row);
                for (i, &pixel) in row.iter().enumerate() {
                    let sx = (u64::from(x) + i as u64) * 512 / u64::from(width);
                    assert_eq!(pixel, crate::ui::rgb565((319 * 512 + sx) as u16));
                }
            }
        }
    }
    #[test]
    fn released_cache_preserves_exact_pixels_phase_and_can_restore_without_decode() {
        let _decoder = image::DECODE_TEST_LOCK.lock().unwrap();
        let mut picture = CachedPicture {
            picture: Picture::decode(include_bytes!("../assets/world-backgrounds/fuji.jpg"), 3)
                .unwrap(),
            cache: Some(Memory::new(512 * 320 * 2).unwrap()),
            width: 512,
            height: 320,
            display: Size {
                width: 1280,
                height: 800,
            },
            phase: 0,
        };
        for phase in [0, 32768] {
            picture.refresh(phase);
            let mut before = [0u32; 16];
            let mut after = [0u32; 16];
            picture.row(1080, 690, &mut before);
            picture.suspend_cache();
            picture.row(1080, 690, &mut after);
            assert_eq!(before, after);
            picture.restore_cache().unwrap();
            picture.row(1080, 690, &mut after);
            assert_eq!(before, after);
        }
    }
    #[test]
    fn crop_covers_bounds_at_both_native_profiles_and_portrait() {
        for (w, h) in [(1280, 800), (2560, 1600), (1024, 768), (800, 1280)] {
            for phase in [0, Q / 3, Q] {
                let c = Crop::new(w, h, phase);
                assert!(c.x + c.width <= u64::from(SIZE.width) * Q);
                assert!(c.y + c.height <= u64::from(SIZE.height) * Q);
                assert!((c.width * u64::from(h)).abs_diff(c.height * u64::from(w)) < 3000);
            }
        }
        assert_eq!(Crop::new(1280, 800, 0), Crop::new(2560, 1600, 0));
    }
    #[test]
    fn motion_freezes_static_input_and_long_gaps_without_repaint_queues() {
        let mut m = Motion::default();
        assert!(!m.tick(0, true, false));
        for t in (10..=5000).step_by(10) {
            m.tick(t, true, false);
        }
        let p = m.phase();
        assert!(p > 0);
        assert!(!m.tick(5001, true, true));
        assert!(!m.tick(5500, true, false));
        assert!(!m.tick(7000, false, false));
        assert_eq!(m.phase(), p);
        m.tick(1000000, true, false);
        assert!(m.phase().abs_diff(p) < 1000);
        let before = m.phase();
        assert!(!m.tick(900000, true, false));
        assert_eq!(m.phase(), before);
    }
    #[test]
    fn genuine_jpeg_pixels_change_with_native_crop_and_bad_assets_fail() {
        let _decoder = image::DECODE_TEST_LOCK.lock().unwrap();
        let p = Picture::decode(include_bytes!("../assets/world-backgrounds/fuji.jpg"), 3).unwrap();
        let mut first = [0u32; 16];
        let mut later = [0u32; 16];
        p.row(Crop::new(1280, 800, 0), 1280, 800, 600, 600, &mut first);
        p.row(Crop::new(1280, 800, Q / 2), 1280, 800, 600, 600, &mut later);
        assert_ne!(first, later);
        assert!(Picture::decode(b"corrupt jpeg", 3).is_err());
        assert!(Picture::decode(&[], 9).is_err());
    }
}
