//! Fixed-capacity game rules, independent of terminal I/O and clocks.
#[path = "gameprobe.rs"]
pub mod probe;

pub const WIDTH: usize = 24;
pub const HEIGHT: usize = 14;
pub const CELLS: usize = WIDTH * HEIGHT;
pub const MINE_WIDTH: usize = 9;
pub const MINE_CELLS: usize = MINE_WIDTH * MINE_WIDTH;
pub const MINE_COUNT: usize = 10;

pub struct Random(u64);

impl Random {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn below(&mut self, limit: usize) -> usize {
        // Gameplay only: a wrapping LCG, not a source of security randomness.
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1);
        ((self.0 >> 32) as usize) % limit
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Playing,
    Lost,
    Won,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

impl Direction {
    pub fn move_cell(self, cell: usize, width: usize, height: usize) -> Option<usize> {
        let (x, y) = (cell % width, cell / width);
        match self {
            Self::Up if y > 0 => Some(cell - width),
            Self::Down if y + 1 < height => Some(cell + width),
            Self::Left if x > 0 => Some(cell - 1),
            Self::Right if x + 1 < width => Some(cell + 1),
            _ => None,
        }
    }

    fn opposite(self, other: Self) -> bool {
        matches!(
            (self, other),
            (Self::Up, Self::Down)
                | (Self::Down, Self::Up)
                | (Self::Left, Self::Right)
                | (Self::Right, Self::Left)
        )
    }
}

pub struct Snake {
    pub body: [usize; CELLS],
    pub len: usize,
    pub food: Option<usize>,
    pub state: State,
    direction: Direction,
    pending: Direction,
    turned: bool,
}

impl Snake {
    pub fn new(random: &mut Random) -> Self {
        let mut game = Self {
            body: [0; CELLS],
            len: 3,
            food: None,
            state: State::Playing,
            direction: Direction::Right,
            pending: Direction::Right,
            turned: false,
        };
        let head = HEIGHT / 2 * WIDTH + WIDTH / 2;
        game.body[..3].copy_from_slice(&[head, head - 1, head - 2]);
        game.place_food(random);
        game
    }

    fn place_food(&mut self, random: &mut Random) {
        if self.len == CELLS {
            self.food = None;
            self.state = State::Won;
            return;
        }
        let mut choice = random.below(CELLS - self.len);
        for cell in 0..CELLS {
            if !self.body[..self.len].contains(&cell) {
                if choice == 0 {
                    self.food = Some(cell);
                    return;
                }
                choice -= 1;
            }
        }
    }

    pub fn turn(&mut self, direction: Direction) {
        if !self.turned && direction != self.direction && !direction.opposite(self.direction) {
            self.pending = direction;
            self.turned = true;
        }
    }

    pub fn tick(&mut self, random: &mut Random) {
        if self.state != State::Playing {
            return;
        }
        self.direction = self.pending;
        self.turned = false;
        let Some(next) = self.direction.move_cell(self.body[0], WIDTH, HEIGHT) else {
            self.state = State::Lost;
            return;
        };
        let growing = self.food == Some(next);
        if self.body[..self.len - usize::from(!growing)].contains(&next) {
            self.state = State::Lost;
            return;
        }
        if growing {
            self.len += 1;
        }
        self.body.copy_within(..self.len - 1, 1);
        self.body[0] = next;
        if growing {
            self.place_food(random);
        }
    }
}

pub struct Mines {
    pub mines: [bool; MINE_CELLS],
    pub adjacent: [u8; MINE_CELLS],
    pub revealed: [bool; MINE_CELLS],
    pub flags: [bool; MINE_CELLS],
    pub state: State,
    pub safe_revealed: usize,
    generated: bool,
}

impl Default for Mines {
    fn default() -> Self {
        Self {
            mines: [false; MINE_CELLS],
            adjacent: [0; MINE_CELLS],
            revealed: [false; MINE_CELLS],
            flags: [false; MINE_CELLS],
            state: State::Playing,
            safe_revealed: 0,
            generated: false,
        }
    }
}

fn neighbors(cell: usize, mut visit: impl FnMut(usize)) {
    let (x, y) = (cell % MINE_WIDTH, cell / MINE_WIDTH);
    for row in y.saturating_sub(1)..=(y + 1).min(MINE_WIDTH - 1) {
        for col in x.saturating_sub(1)..=(x + 1).min(MINE_WIDTH - 1) {
            let next = row * MINE_WIDTH + col;
            if next != cell {
                visit(next);
            }
        }
    }
}

impl Mines {
    fn generate(&mut self, first: usize, random: &mut Random) {
        let mut candidates = [0; MINE_CELLS];
        let mut len = 0;
        for cell in 0..MINE_CELLS {
            if cell != first {
                candidates[len] = cell;
                len += 1;
            }
        }
        for i in 0..MINE_COUNT {
            let choice = i + random.below(len - i);
            candidates.swap(i, choice);
            self.mines[candidates[i]] = true;
            neighbors(candidates[i], |cell| self.adjacent[cell] += 1);
        }
        self.generated = true;
    }

    pub fn flag(&mut self, cell: usize) {
        if cell < MINE_CELLS && self.state == State::Playing && !self.revealed[cell] {
            self.flags[cell] = !self.flags[cell];
        }
    }

    pub fn reveal(&mut self, cell: usize, random: &mut Random) {
        if cell >= MINE_CELLS
            || self.state != State::Playing
            || self.flags[cell]
            || self.revealed[cell]
        {
            return;
        }
        if !self.generated {
            self.generate(cell, random);
        }
        if self.mines[cell] {
            self.state = State::Lost;
            return;
        }
        let mut queue = [0; MINE_CELLS];
        queue[0] = cell;
        self.revealed[cell] = true;
        let (mut head, mut tail) = (0, 1);
        while head < tail {
            let current = queue[head];
            head += 1;
            self.safe_revealed += 1;
            if self.adjacent[current] == 0 {
                neighbors(current, |next| {
                    if !self.revealed[next] && !self.flags[next] && !self.mines[next] {
                        self.revealed[next] = true;
                        queue[tail] = next;
                        tail += 1;
                    }
                });
            }
        }
        if self.safe_revealed == MINE_CELLS - MINE_COUNT {
            self.state = State::Won;
        }
    }
}
