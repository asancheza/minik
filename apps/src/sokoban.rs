use crate::board_games::Direction;

pub const WIDTH: usize = 10;
pub const HEIGHT: usize = 8;
pub const CELLS: usize = WIDTH * HEIGHT;
pub const LEVELS: usize = 3;
const MAPS: [[[u8; WIDTH]; HEIGHT]; LEVELS] = [
    [
        *b"##########",
        *b"#        #",
        *b"#  @$ .  #",
        *b"#        #",
        *b"#        #",
        *b"#        #",
        *b"#        #",
        *b"##########",
    ],
    [
        *b"##########",
        *b"#        #",
        *b"# @ $ .  #",
        *b"#   $ .  #",
        *b"#        #",
        *b"#        #",
        *b"#        #",
        *b"##########",
    ],
    [
        *b"##########",
        *b"#        #",
        *b"# @      #",
        *b"# $$     #",
        *b"#   . .  #",
        *b"#        #",
        *b"#        #",
        *b"##########",
    ],
];

#[derive(Clone, Copy)]
struct Undo {
    player: u8,
    from: u8,
    to: u8,
    pushed: bool,
}

pub struct Board {
    pub walls: [bool; CELLS],
    pub goals: [bool; CELLS],
    pub crates: [bool; CELLS],
    pub player: usize,
    pub level: usize,
    pub moves: u64,
    pub pushes: u64,
    pub won: bool,
    history: [Undo; 128],
    history_len: usize,
}

impl Board {
    pub fn new(level: usize) -> Self {
        let level = level % LEVELS;
        let mut game = Self {
            walls: [false; CELLS],
            goals: [false; CELLS],
            crates: [false; CELLS],
            player: 0,
            level,
            moves: 0,
            pushes: 0,
            won: false,
            history: [Undo {
                player: 0,
                from: 0,
                to: 0,
                pushed: false,
            }; 128],
            history_len: 0,
        };
        for (y, row) in MAPS[level].iter().enumerate() {
            for (x, byte) in row.iter().enumerate() {
                let i = y * WIDTH + x;
                game.walls[i] = *byte == b'#';
                game.goals[i] = *byte == b'.';
                game.crates[i] = *byte == b'$';
                if *byte == b'@' {
                    game.player = i;
                }
            }
        }
        game
    }

    pub fn step(&mut self, direction: Direction) -> bool {
        if self.won {
            return false;
        }
        let Some(next) = direction.move_cell(self.player, WIDTH, HEIGHT) else {
            return false;
        };
        if self.walls[next] {
            return false;
        }
        let pushed = self.crates[next];
        let mut to = next;
        if pushed {
            let Some(dest) = direction.move_cell(next, WIDTH, HEIGHT) else {
                return false;
            };
            if self.walls[dest] || self.crates[dest] {
                return false;
            }
            to = dest;
            self.crates[next] = false;
            self.crates[to] = true;
            self.pushes += 1;
        }
        if self.history_len == self.history.len() {
            self.history.copy_within(1.., 0);
            self.history_len -= 1;
        }
        self.history[self.history_len] = Undo {
            player: self.player as u8,
            from: next as u8,
            to: to as u8,
            pushed,
        };
        self.history_len += 1;
        self.player = next;
        self.moves += 1;
        self.won = self
            .goals
            .iter()
            .enumerate()
            .all(|(i, goal)| !goal || self.crates[i]);
        true
    }

    pub fn undo(&mut self) -> bool {
        if self.history_len == 0 {
            return false;
        }
        self.history_len -= 1;
        let undo = self.history[self.history_len];
        self.player = undo.player as usize;
        if undo.pushed {
            self.crates[undo.to as usize] = false;
            self.crates[undo.from as usize] = true;
            self.pushes -= 1;
        }
        self.moves -= 1;
        self.won = false;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pushes_solve_undo_and_restart() {
        let mut b = Board::new(0);
        let initial = b.crates;
        assert!(b.step(Direction::Right));
        assert!(!b.won);
        assert!(b.step(Direction::Right));
        assert!(b.won);
        assert_eq!(b.pushes, 2);
        assert!(!b.step(Direction::Right));
        assert!(b.undo());
        assert!(!b.won);
        assert!(b.undo());
        assert_eq!(b.crates, initial);
        assert_eq!((b.moves, b.pushes), (0, 0));
        assert!(!b.undo());
        let mut b = Board::new(1);
        for dir in [
            Direction::Right,
            Direction::Right,
            Direction::Right,
            Direction::Left,
            Direction::Left,
            Direction::Down,
            Direction::Right,
            Direction::Right,
        ] {
            assert!(b.step(dir));
        }
        assert!(b.won);
    }
    #[test]
    fn walls_crates_and_bounded_undo() {
        let mut b = Board::new(0);
        for _ in 0..4 {
            b.step(Direction::Left);
        }
        let before = (b.player, b.moves, b.crates);
        assert!(!b.step(Direction::Left));
        assert_eq!((b.player, b.moves, b.crates), before);
        for _ in 0..200 {
            b.step(Direction::Down);
            b.step(Direction::Up);
        }
        let moves = b.moves;
        let mut undone = 0;
        while b.undo() {
            undone += 1;
        }
        assert!(undone < moves);
        assert_eq!(b.moves, moves - undone);
    }
    #[test]
    fn final_original_level_is_solvable() {
        use Direction::{Down as D, Left as L, Right as R, Up as U};
        let mut b = Board::new(2);
        for dir in [
            R, D, R, D, D, L, L, U, R, R, R, U, U, L, L, L, D, L, D, R, R,
        ] {
            assert!(b.step(dir));
        }
        assert!(b.won);
    }
}
