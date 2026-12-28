//! Shared fixed-capacity Minesweeper rules for terminal and native graphical clients.
use super::{Random, State, MINE_CELLS, MINE_COUNT, MINE_WIDTH};

pub struct Mines {
    pub mines: [bool; MINE_CELLS],
    pub adjacent: [u8; MINE_CELLS],
    pub revealed: [bool; MINE_CELLS],
    pub flags: [bool; MINE_CELLS],
    pub state: State,
    pub safe_revealed: usize,
    pub(super) generated: bool,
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

pub(super) fn neighbors(cell: usize, mut visit: impl FnMut(usize)) {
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
