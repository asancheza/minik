//! Bounded row-fragment aggregation. Storage is owned by the caller, not the stack.
#[derive(Default)]
pub struct Batch {
    x: u64,
    y: u64,
    width: usize,
    len: usize,
}

impl Batch {
    pub fn append(&mut self, storage: &mut [u32], x: u64, y: u64, pixels: &[u32]) -> bool {
        if pixels.is_empty() || self.len + pixels.len() > storage.len() {
            return false;
        }
        if self.len == 0 {
            self.x = x;
            self.y = y;
            self.width = 0;
        } else if self.width == 0 {
            if y == self.y && x == self.x + self.len as u64 && self.len + pixels.len() <= 2560 {
                // Still collecting the first row.
            } else if y == self.y + 1 && x == self.x && pixels.len() <= self.len {
                self.width = self.len;
            } else {
                return false;
            }
        }
        if self.width != 0 {
            let row = self.len / self.width;
            let column = self.len % self.width;
            if row >= 32
                || y != self.y + row as u64
                || x != self.x + column as u64
                || column + pixels.len() > self.width
            {
                return false;
            }
        }
        storage[self.len..self.len + pixels.len()].copy_from_slice(pixels);
        self.len += pixels.len();
        true
    }

    pub fn flush<E>(
        &mut self,
        storage: &[u32],
        mut submit: impl FnMut(u64, u64, usize, usize, &[u32]) -> Result<(), E>,
    ) -> Result<(), E> {
        if self.len == 0 {
            return Ok(());
        }
        let width = if self.width == 0 {
            self.len
        } else {
            self.width
        };
        let rows = self.len / width;
        submit(self.x, self.y, width, rows, &storage[..rows * width])?;
        let tail = self.len % width;
        if tail != 0 {
            submit(
                self.x,
                self.y + rows as u64,
                tail,
                1,
                &storage[rows * width..self.len],
            )?;
        }
        self.len = 0;
        self.width = 0;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fragments_pack_rows_and_preserve_incomplete_tail() {
        let mut batch = Batch::default();
        let mut storage = [0; 4096];
        for (x, y, p) in [
            (7, 9, &[1, 2][..]),
            (9, 9, &[3][..]),
            (7, 10, &[4][..]),
            (8, 10, &[5, 6][..]),
            (7, 11, &[7][..]),
        ] {
            assert!(batch.append(&mut storage, x, y, p));
        }
        let mut output = std::vec::Vec::new();
        batch
            .flush(&storage, |x, y, w, h, p| {
                output.push((x, y, w, h, p.to_vec()));
                Ok::<_, ()>(())
            })
            .unwrap();
        assert_eq!(
            output,
            [
                (7, 9, 3, 2, std::vec![1, 2, 3, 4, 5, 6]),
                (7, 11, 1, 1, std::vec![7])
            ]
        );
    }

    #[test]
    fn full_frame_uses_exact_pixels_and_bounded_blocks() {
        for (capacity, width) in [2048, 4096].into_iter().flat_map(|capacity| {
            [18, 960, 1280, 2560].map(|width| (capacity, width))
        }) {
            let mut storage = std::vec![0; capacity];
            let mut batch = Batch::default();
            let mut output = std::vec::Vec::new();
            let mut flush = |x, y, w, h, p: &[u32]| {
                assert!(h <= 32 && w * h <= capacity);
                for row in 0..h {
                    for column in 0..w {
                        assert_eq!(
                            p[row * w + column],
                            ((y as usize + row) * width + x as usize + column) as u32
                        );
                    }
                }
                output.push(p.len());
                Ok::<_, ()>(())
            };
            for y in 0..70 {
                for x in (0..width).step_by(960) {
                    let p: std::vec::Vec<u32> = (x..(x + 960).min(width))
                        .map(|x| (y * width + x) as u32)
                        .collect();
                    if !batch.append(&mut storage, x as u64, y as u64, &p) {
                        batch.flush(&storage, &mut flush).unwrap();
                        assert!(batch.append(&mut storage, x as u64, y as u64, &p));
                    }
                }
            }
            batch.flush(&storage, flush).unwrap();
            assert_eq!(output.iter().sum::<usize>(), width * 70);
            assert!(output.len() < 70 * width.div_ceil(960));
        }
    }

    #[test]
    fn discontinuity_and_failure_never_drop_pixels() {
        let mut batch = Batch::default();
        let mut storage = [0; 4096];
        assert!(batch.append(&mut storage, 0, 0, &[1, 2]));
        assert!(!batch.append(&mut storage, 9, 0, &[3]));
        assert_eq!(batch.flush(&storage, |_, _, _, _, _| Err(17)), Err(17));
        let mut saved = std::vec::Vec::new();
        batch
            .flush(&storage, |_, _, _, _, p| {
                saved.extend_from_slice(p);
                Ok::<_, ()>(())
            })
            .unwrap();
        assert_eq!(saved, [1, 2]);
    }
}
