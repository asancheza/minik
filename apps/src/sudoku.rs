pub const PUZZLE: &[u8; 81] =
    b"530070000600195000098000060800060003400803001700020006060000280000419005000080079";
pub const SOLUTION: &[u8; 81] =
    b"534678912672195348198342567859761423426853791713924856961537284287419635345286179";

pub struct Board {
    pub cells: [u8; 81],
}
impl Default for Board {
    fn default() -> Self {
        Self {
            cells: PUZZLE.map(|c| c - b'0'),
        }
    }
}
impl Board {
    pub fn set(&mut self, index: usize, digit: u8) -> bool {
        if index < 81 && digit <= 9 && PUZZLE[index] == b'0' {
            self.cells[index] = digit;
            true
        } else {
            false
        }
    }
    pub fn conflict(&self, index: usize) -> bool {
        let value = self.cells[index];
        value != 0
            && (0..81).any(|i| {
                i != index
                    && self.cells[i] == value
                    && (i / 9 == index / 9
                        || i % 9 == index % 9
                        || (i / 27 == index / 27 && i % 9 / 3 == index % 9 / 3))
            })
    }
    pub fn complete(&self) -> bool {
        (0..81).all(|i| self.cells[i] != 0 && !self.conflict(i))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn solutions(board: &mut Board) -> usize {
        let Some(i) = board.cells.iter().position(|v| *v == 0) else {
            return usize::from(board.complete());
        };
        let mut count = 0;
        for d in 1..=9 {
            board.cells[i] = d;
            if !board.conflict(i) {
                count += solutions(board);
                if count > 1 {
                    break;
                }
            }
        }
        board.cells[i] = 0;
        count
    }
    #[test]
    fn unique_puzzle_protected_givens_and_conflicts() {
        let mut b = Board::default();
        assert_eq!(solutions(&mut b), 1);
        assert!(!b.set(0, 1));
        assert!(b.set(2, 5));
        assert!(b.conflict(2));
        assert!(!b.complete());
        b.cells = SOLUTION.map(|c| c - b'0');
        assert!(b.complete());
        for i in 0..81 {
            assert!(PUZZLE[i] == b'0' || PUZZLE[i] == SOLUTION[i]);
        }
    }
}
