//! Retained scene beneath the pointer, bounded at both supported physical scales.
pub const PIXELS: usize = 18 * 28 * 4;
pub type Area = (u64, u64, usize, usize);

pub struct Backing {
    area: Option<Area>,
    valid: [u64; PIXELS.div_ceil(64)],
}
impl Backing {
    pub fn new() -> Self {
        Self {
            area: None,
            valid: [0; PIXELS.div_ceil(64)],
        }
    }
    pub fn prepare(&mut self, area: Area) {
        assert!(area.2 * area.3 <= PIXELS);
        if self.area != Some(area) {
            self.area = Some(area);
            self.valid.fill(0);
        }
    }
    pub fn capture(&mut self, storage: &mut [u32], x: u64, y: u64, pixels: &[u32]) {
        let Some((left, top, width, height)) = self.area else {
            return;
        };
        if y < top || y >= top + height as u64 {
            return;
        }
        let begin = x.max(left);
        let end = (x + pixels.len() as u64).min(left + width as u64);
        for column in begin..end {
            let index = (y - top) as usize * width + (column - left) as usize;
            storage[index] = pixels[(column - x) as usize];
            self.valid[index / 64] |= 1 << (index % 64);
        }
    }
    pub fn ready(&self, area: Area) -> bool {
        self.area == Some(area)
            && (0..area.2 * area.3).all(|index| self.valid[index / 64] & (1 << (index % 64)) != 0)
    }
    pub fn row<'a>(&self, storage: &'a [u32], row: usize) -> &'a [u32] {
        let width = self.area.expect("prepared pointer backing").2;
        &storage[row * width..(row + 1) * width]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fragmented_capture_retains_scene_and_partial_updates_without_pointer() {
        let mut backing = Backing::new();
        let mut storage = [0; PIXELS];
        let area = (10, 20, 3, 2);
        backing.prepare(area);
        backing.capture(&mut storage, 9, 20, &[99, 1, 2]);
        backing.capture(&mut storage, 12, 20, &[3, 99]);
        assert!(!backing.ready(area));
        backing.capture(&mut storage, 10, 21, &[4, 5, 6]);
        assert!(backing.ready(area));
        backing.capture(&mut storage, 11, 20, &[7]);
        assert_eq!(backing.row(&storage, 0), [1, 7, 3]);
        assert_eq!(backing.row(&storage, 1), [4, 5, 6]);
        backing.prepare((11, 20, 3, 2));
        assert!(!backing.ready(area));
        assert!(!backing.ready((11, 20, 3, 2)));
    }
    #[test]
    fn hidpi_and_clipped_cursor_have_no_uninitialized_reuse() {
        let mut backing = Backing::new();
        let mut storage = [0; PIXELS];
        for (width, height) in [(36, 56), (1, 1), (18, 28)] {
            let area = (2540, 1590, width, height);
            backing.prepare(area);
            for row in 0..height {
                backing.capture(
                    &mut storage,
                    area.0,
                    area.1 + row as u64,
                    &[0x246abd; 36][..width],
                );
            }
            assert!(backing.ready(area));
            assert_eq!(backing.row(&storage, height - 1), &[0x246abd; 36][..width]);
        }
    }
}
