use crate::game2048::Random;
pub const WIDTH: usize = 10;
pub const HEIGHT: usize = 18;
// Clockwise rotations are performed inside each piece's 4x4 box, without kicks.
const SHAPES: [[(i8, i8); 4]; 7] = [
    [(0, 1), (1, 1), (2, 1), (3, 1)],
    [(1, 1), (2, 1), (1, 2), (2, 2)],
    [(1, 0), (0, 1), (1, 1), (2, 1)],
    [(1, 0), (2, 0), (0, 1), (1, 1)],
    [(0, 0), (1, 0), (1, 1), (2, 1)],
    [(0, 0), (0, 1), (1, 1), (2, 1)],
    [(2, 0), (0, 1), (1, 1), (2, 1)],
];
pub struct Board {
    pub cells: [bool; WIDTH * HEIGHT],
    pub piece: usize,
    pub rotation: u8,
    pub x: i8,
    pub y: i8,
    pub score: u64,
    pub lines: u64,
    pub lost: bool,
}
impl Board {
    pub fn new(random: &mut Random) -> Self {
        Self {
            cells: [false; WIDTH * HEIGHT],
            piece: random.below(7),
            rotation: 0,
            x: 3,
            y: 0,
            score: 0,
            lines: 0,
            lost: false,
        }
    }
    pub fn blocks(&self, x: i8, y: i8, rotation: u8) -> [(i8, i8); 4] {
        SHAPES[self.piece].map(|(mut a, mut b)| {
            if self.piece != 1 {
                for _ in 0..rotation % 4 {
                    (a, b) = (3 - b, a);
                }
            }
            (x + a, y + b)
        })
    }
    fn fits(&self, x: i8, y: i8, rotation: u8) -> bool {
        self.blocks(x, y, rotation).iter().all(|&(a, b)| {
            a >= 0
                && a < WIDTH as i8
                && b >= 0
                && b < HEIGHT as i8
                && !self.cells[b as usize * WIDTH + a as usize]
        })
    }
    pub fn move_by(&mut self, dx: i8) {
        if !self.lost && self.fits(self.x + dx, self.y, self.rotation) {
            self.x += dx;
        }
    }
    pub fn rotate(&mut self) {
        let r = (self.rotation + 1) % 4;
        if !self.lost && self.fits(self.x, self.y, r) {
            self.rotation = r;
        }
    }
    pub fn step(&mut self, random: &mut Random) -> bool {
        if self.lost {
            return false;
        }
        if self.fits(self.x, self.y + 1, self.rotation) {
            self.y += 1;
            return true;
        }
        for (x, y) in self.blocks(self.x, self.y, self.rotation) {
            self.cells[y as usize * WIDTH + x as usize] = true;
        }
        self.clear_lines();
        self.piece = random.below(7);
        self.rotation = 0;
        self.x = 3;
        self.y = 0;
        self.lost = !self.fits(self.x, self.y, 0);
        false
    }
    pub fn drop_piece(&mut self, random: &mut Random) {
        while self.step(random) {
            self.score = self.score.saturating_add(1);
        }
    }
    fn clear_lines(&mut self) {
        let mut dst = HEIGHT;
        for src in (0..HEIGHT).rev() {
            if self.cells[src * WIDTH..(src + 1) * WIDTH]
                .iter()
                .all(|v| *v)
            {
                self.lines = self.lines.saturating_add(1);
                self.score = self.score.saturating_add(100);
            } else {
                dst -= 1;
                self.cells
                    .copy_within(src * WIDTH..(src + 1) * WIDTH, dst * WIDTH);
            }
        }
        self.cells[..dst * WIDTH].fill(false);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rotation_collision_multiple_lines_and_finished_input() {
        let mut rng = Random::new(9);
        let mut b = Board::new(&mut rng);
        b.piece = 0;
        let horizontal = b.blocks(b.x, b.y, b.rotation);
        b.rotate();
        assert_ne!(b.blocks(b.x, b.y, b.rotation), horizontal);
        assert!(b.fits(b.x, b.y, b.rotation));
        b.x = -2;
        let before = b.rotation;
        b.rotate();
        assert_eq!(b.rotation, before, "rotation cannot cross the wall");

        b.cells[(HEIGHT - 2) * WIDTH..].fill(true);
        b.cells[(HEIGHT - 3) * WIDTH + 2] = true;
        b.clear_lines();
        assert_eq!(b.lines, 2);
        assert!(b.cells[(HEIGHT - 1) * WIDTH + 2]);
        assert_eq!(b.cells.iter().filter(|v| **v).count(), 1);
        b.lost = true;
        let before = (b.x, b.y, b.rotation, b.score, b.cells);
        b.move_by(1);
        b.rotate();
        b.drop_piece(&mut rng);
        assert_eq!((b.x, b.y, b.rotation, b.score, b.cells), before);
    }
    #[test]
    fn collision_lock_clear_and_loss() {
        let mut rng = Random::new(1);
        let mut b = Board::new(&mut rng);
        b.piece = 1;
        for _ in 0..20 {
            b.move_by(-1);
        }
        assert_eq!(b.x, -1);
        b.drop_piece(&mut rng);
        assert_eq!(b.cells.iter().filter(|v| **v).count(), 4);
        b.cells[(HEIGHT - 1) * WIDTH..].fill(true);
        b.clear_lines();
        assert_eq!(b.lines, 1);
        assert_eq!(b.cells.iter().filter(|v| **v).count(), 2);
        b.cells.fill(true);
        b.x = 3;
        b.y = 0;
        b.step(&mut rng);
        // Full rows are removed before spawning the next piece.
        assert!(!b.lost);
        b.cells.fill(false);
        b.cells[..WIDTH * 4].fill(true);
        for row in 0..4 {
            b.cells[row * WIDTH] = false;
        }
        b.step(&mut rng);
        assert!(b.lost);
    }
}
