//! Prism Grove: original, fixed-capacity swap/match/cascade rules.
use crate::game2048::Random;
pub const WIDTH: usize = 8;
pub const CELLS: usize = WIDTH * WIDTH;
pub const TARGET: u64 = 600;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Idle,
    Clearing,
    Falling,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Playing,
    Won,
    Lost,
}
#[derive(Debug, PartialEq, Eq)]
pub enum SwapError {
    InvalidCell,
    NotAdjacent,
    NoMatch,
    Busy,
    Finished,
}

pub struct Board {
    pub cells: [u8; CELLS],
    pub score: u64,
    pub moves: u8,
    pub phase: Phase,
    pub state: State,
    pub matched: u64,
    pub cascade: u16,
    pub reshuffled: bool,
}

pub fn matches(cells: &[u8; CELLS]) -> u64 {
    let mut mask = 0;
    for i in 0..CELLS {
        if cells[i] == 0 {
            continue;
        }
        if i % WIDTH + 2 < WIDTH && cells[i] == cells[i + 1] && cells[i] == cells[i + 2] {
            mask |= (1 << i) | (1 << (i + 1)) | (1 << (i + 2));
        }
        if i + 2 * WIDTH < CELLS && cells[i] == cells[i + WIDTH] && cells[i] == cells[i + 2 * WIDTH]
        {
            mask |= (1 << i) | (1 << (i + WIDTH)) | (1 << (i + 2 * WIDTH));
        }
    }
    mask
}

impl Board {
    pub fn new(random: &mut Random) -> Self {
        let mut b = Self {
            cells: [0; CELLS],
            score: 0,
            moves: 20,
            phase: Phase::Idle,
            state: State::Playing,
            matched: 0,
            cascade: 0,
            reshuffled: false,
        };
        b.scramble(random);
        b.reshuffled = false;
        b
    }
    pub fn has_move(&self) -> bool {
        for i in 0..CELLS {
            for next in [
                if i % WIDTH + 1 < WIDTH {
                    Some(i + 1)
                } else {
                    None
                },
                if i + WIDTH < CELLS {
                    Some(i + WIDTH)
                } else {
                    None
                },
            ]
            .into_iter()
            .flatten()
            {
                let mut cells = self.cells;
                cells.swap(i, next);
                if matches(&cells) != 0 {
                    return true;
                }
            }
        }
        false
    }
    fn scramble(&mut self, random: &mut Random) {
        for i in 0..CELLS {
            let start = random.below(6) as u8;
            for offset in 0..6 {
                let value = (start + offset) % 6 + 1;
                if !(i % WIDTH >= 2 && self.cells[i - 1] == value && self.cells[i - 2] == value
                    || i >= WIDTH * 2
                        && self.cells[i - WIDTH] == value
                        && self.cells[i - WIDTH * 2] == value)
                {
                    self.cells[i] = value;
                    break;
                }
            }
        }
        if self.state == State::Playing && !self.has_move() {
            self.cells = core::array::from_fn(|i| ((i % WIDTH + 2 * (i / WIDTH)) % 6 + 1) as u8);
            self.cells[0] = 1;
            self.cells[1] = 2;
            self.cells[2] = 1;
            self.cells[9] = 1;
        }
        self.reshuffled = true;
    }
    pub fn swap(&mut self, a: usize, b: usize) -> Result<(), SwapError> {
        if self.state != State::Playing {
            return Err(SwapError::Finished);
        }
        if self.phase != Phase::Idle {
            return Err(SwapError::Busy);
        }
        if a >= CELLS || b >= CELLS {
            return Err(SwapError::InvalidCell);
        }
        if !(a / WIDTH == b / WIDTH && a.abs_diff(b) == 1
            || a % WIDTH == b % WIDTH && a.abs_diff(b) == WIDTH)
        {
            return Err(SwapError::NotAdjacent);
        }
        self.cells.swap(a, b);
        self.matched = matches(&self.cells);
        if self.matched == 0 {
            self.cells.swap(a, b);
            return Err(SwapError::NoMatch);
        }
        self.moves -= 1;
        self.cascade = 1;
        self.phase = Phase::Clearing;
        self.reshuffled = false;
        Ok(())
    }
    fn gravity(&mut self, random: &mut Random) {
        for x in 0..WIDTH {
            let mut dst = WIDTH;
            for y in (0..WIDTH).rev() {
                let value = self.cells[y * WIDTH + x];
                if value != 0 {
                    dst -= 1;
                    self.cells[dst * WIDTH + x] = value;
                }
            }
            for y in 0..dst {
                self.cells[y * WIDTH + x] = random.below(6) as u8 + 1;
            }
        }
    }
    pub fn advance(&mut self, random: &mut Random) -> bool {
        if self.state != State::Playing {
            return false;
        }
        match self.phase {
            Phase::Idle => false,
            Phase::Clearing => {
                for i in 0..CELLS {
                    if self.matched & (1 << i) != 0 {
                        self.cells[i] = 0;
                    }
                }
                self.score = self.score.saturating_add(
                    u64::from(self.matched.count_ones()) * 10 * u64::from(self.cascade),
                );
                self.phase = Phase::Falling;
                true
            }
            Phase::Falling => {
                self.gravity(random);
                self.matched = matches(&self.cells);
                if self.matched != 0 {
                    self.cascade = self.cascade.saturating_add(1);
                    self.phase = Phase::Clearing;
                } else {
                    self.phase = Phase::Idle;
                    if self.score >= TARGET {
                        self.state = State::Won;
                    } else if self.moves == 0 {
                        self.state = State::Lost;
                    }
                    if !self.has_move() {
                        self.scramble(random);
                    }
                    self.matched = 0;
                }
                true
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> Board {
        let mut b = Board::new(&mut Random::new(1));
        b.cells = core::array::from_fn(|i| ((i % 8 + 2 * (i / 8)) % 6 + 1) as u8);
        b.cells[0] = 1;
        b.cells[1] = 2;
        b.cells[2] = 1;
        b.cells[9] = 1;
        b
    }
    #[test]
    fn valid_swap_invalid_moves_and_cascade_finish() {
        let mut b = fixture();
        let before = b.cells;
        assert_eq!(b.swap(64, 0), Err(SwapError::InvalidCell));
        assert_eq!(b.swap(7, 8), Err(SwapError::NotAdjacent));
        assert_eq!(b.swap(30, 31), Err(SwapError::NoMatch));
        assert_eq!(b.cells, before);
        assert_eq!(b.moves, 20);
        b.swap(1, 9).unwrap();
        assert_eq!(b.moves, 19);
        assert_eq!(b.swap(0, 1), Err(SwapError::Busy));
        let mut rng = Random::new(5);
        b.advance(&mut rng);
        assert_eq!(b.score, 30);
        for _ in 0..40 {
            b.advance(&mut rng);
        }
        assert_eq!(b.phase, Phase::Idle);
        assert_eq!(matches(&b.cells), 0);
        assert!(b.has_move());
    }
    #[test]
    fn cross_matches_deduplicate_and_gravity_preserves_order() {
        let mut b = fixture();
        b.cells = core::array::from_fn(|i| ((i % 8 + 2 * (i / 8)) % 6 + 1) as u8);
        for i in [26, 27, 28, 19, 35] {
            b.cells[i] = 1;
        }
        b.matched = matches(&b.cells);
        assert_eq!(b.matched.count_ones(), 5);
        b.phase = Phase::Clearing;
        b.cascade = 1;
        b.advance(&mut Random::new(8));
        assert_eq!(b.score, 50);
        for (y, value) in [1, 2, 0, 3, 0, 4, 5, 6].into_iter().enumerate() {
            b.cells[y * 8] = value;
        }
        b.gravity(&mut Random::new(9));
        assert_eq!(
            core::array::from_fn::<_, 6, _>(|i| b.cells[(i + 2) * 8]),
            [1, 2, 3, 4, 5, 6]
        );
    }
    #[test]
    fn falling_matches_start_another_scored_cascade() {
        let mut b = fixture();
        b.cells = core::array::from_fn(|i| ((i % 8 + 2 * (i / 8)) % 6 + 1) as u8);
        b.cells[..3].fill(6);
        b.phase = Phase::Falling;
        b.cascade = 1;
        b.score = 30;
        let mut rng = Random::new(7);
        assert!(b.advance(&mut rng));
        assert_eq!(b.phase, Phase::Clearing);
        assert_eq!(b.cascade, 2);
        assert_eq!(b.matched.count_ones(), 3);
        assert!(b.advance(&mut rng));
        assert_eq!(b.score, 90);
        assert!(b.cells[..3].iter().all(|value| *value == 0));
    }
    #[test]
    fn target_last_move_and_initial_playability() {
        for seed in 0..32 {
            let b = Board::new(&mut Random::new(seed));
            assert_eq!(matches(&b.cells), 0);
            assert!(b.has_move());
        }
        let mut b = fixture();
        b.score = TARGET - 30;
        b.moves = 1;
        b.swap(1, 9).unwrap();
        let mut rng = Random::new(2);
        for _ in 0..40 {
            b.advance(&mut rng);
        }
        assert_eq!(b.state, State::Won);
        assert_eq!(b.swap(1, 9), Err(SwapError::Finished));
        let mut b = fixture();
        b.moves = 1;
        b.swap(1, 9).unwrap();
        for _ in 0..40 {
            b.advance(&mut rng);
        }
        assert_eq!(b.state, State::Lost);
    }
}
