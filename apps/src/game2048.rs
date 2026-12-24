#[derive(Clone, Copy)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

pub struct Random(u64);
impl Random {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }
    pub fn below(&mut self, n: usize) -> usize {
        // Gameplay only; this LCG makes no security guarantees.
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1);
        ((self.0 >> 32) as usize) % n
    }
}

#[derive(Default)]
pub struct Board {
    pub cells: [u32; 16],
    pub score: u64,
}

impl Board {
    pub fn new(random: &mut Random) -> Self {
        let mut board = Self::default();
        board.spawn(random);
        board.spawn(random);
        board
    }
    pub fn spawn(&mut self, random: &mut Random) {
        let empty = self.cells.iter().filter(|v| **v == 0).count();
        if empty == 0 {
            return;
        }
        let mut choice = random.below(empty);
        for cell in &mut self.cells {
            if *cell == 0 {
                if choice == 0 {
                    *cell = if random.below(10) == 0 { 4 } else { 2 };
                    return;
                }
                choice -= 1;
            }
        }
    }
    pub fn slide(&mut self, direction: Direction) -> bool {
        let old = self.cells;
        for line in 0..4 {
            let indices = core::array::from_fn::<_, 4, _>(|i| match direction {
                Direction::Left => line * 4 + i,
                Direction::Right => line * 4 + 3 - i,
                Direction::Up => i * 4 + line,
                Direction::Down => (3 - i) * 4 + line,
            });
            let mut values = [0u32; 4];
            let mut len = 0;
            for index in indices {
                if self.cells[index] != 0 {
                    values[len] = self.cells[index];
                    len += 1;
                }
            }
            let (mut src, mut dst) = (0, 0);
            while src < len {
                let mut value = values[src];
                if src + 1 < len && value == values[src + 1] {
                    if let Some(merged) = value.checked_mul(2) {
                        value = merged;
                        self.score = self.score.saturating_add(u64::from(value));
                        src += 1;
                    }
                }
                self.cells[indices[dst]] = value;
                src += 1;
                dst += 1;
            }
            for index in &indices[dst..] {
                self.cells[*index] = 0;
            }
        }
        old != self.cells
    }
    pub fn won(&self) -> bool {
        self.cells.iter().any(|v| *v >= 2048)
    }
    pub fn lost(&self) -> bool {
        for i in 0..16 {
            let v = self.cells[i];
            if v == 0
                || (i % 4 < 3 && v == self.cells[i + 1] && v.checked_mul(2).is_some())
                || (i < 12 && v == self.cells[i + 4] && v.checked_mul(2).is_some())
            {
                return false;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn merge_once_and_no_move() {
        let mut b = Board::default();
        b.cells[..4].copy_from_slice(&[2, 2, 2, 2]);
        assert!(b.slide(Direction::Left));
        assert_eq!(&b.cells[..4], &[4, 4, 0, 0]);
        assert_eq!(b.score, 8);
        b.slide(Direction::Right);
        assert_eq!(&b.cells[..4], &[0, 0, 0, 8]);
        assert!(!b.slide(Direction::Right));
        b.cells = [2, 4, 2, 4, 4, 2, 4, 2, 2, 4, 2, 4, 4, 2, 4, 2];
        assert!(b.lost());
        b.cells[0] = 4;
        assert!(!b.lost());
    }
}
