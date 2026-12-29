//! Small, allocation-free chess. White is local; optional Black CPU scans 128
//! candidate moves per tick, never a recursive search.
use crate::board_games::Mode;

pub const PAWN: i8 = 1;
pub const KNIGHT: i8 = 2;
pub const BISHOP: i8 = 3;
pub const ROOK: i8 = 4;
pub const QUEEN: i8 = 5;
pub const KING: i8 = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Move {
    pub from: u8,
    pub to: u8,
    pub promotion: i8,
}
impl Move {
    pub fn new(from: usize, to: usize, promotion: i8) -> Self {
        Self {
            from: from as u8,
            to: to as u8,
            promotion,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Playing,
    Mate(i8),
    Stalemate,
    FiftyMove,
    Repetition,
    Material,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Position {
    pub cells: [i8; 64],
    pub turn: i8,
    // White king/queen side, Black king/queen side.
    pub castling: u8,
    pub en_passant: Option<u8>,
}
impl Default for Position {
    fn default() -> Self {
        let mut cells = [0; 64];
        let back = [ROOK, KNIGHT, BISHOP, QUEEN, KING, BISHOP, KNIGHT, ROOK];
        for i in 0..8 {
            cells[i] = -back[i];
            cells[i + 8] = -PAWN;
            cells[i + 48] = PAWN;
            cells[i + 56] = back[i];
        }
        Self {
            cells,
            turn: 1,
            castling: 15,
            en_passant: None,
        }
    }
}

fn square(x: i32, y: i32) -> Option<usize> {
    ((0..8).contains(&x) && (0..8).contains(&y)).then_some((y * 8 + x) as usize)
}

impl Position {
    pub fn attacked(&self, at: usize, by: i8) -> bool {
        let (x, y) = ((at % 8) as i32, (at / 8) as i32);
        for from in 0..64 {
            let piece = self.cells[from];
            if piece.signum() != by {
                continue;
            }
            let (fx, fy) = ((from % 8) as i32, (from / 8) as i32);
            let (dx, dy) = (x - fx, y - fy);
            let hit = match piece.abs() {
                PAWN => dx.abs() == 1 && dy == -by as i32,
                KNIGHT => dx.abs() * dy.abs() == 2,
                KING => dx.abs().max(dy.abs()) == 1,
                BISHOP => dx != 0 && dx.abs() == dy.abs() && self.clear(from, at),
                ROOK => (dx == 0) != (dy == 0) && self.clear(from, at),
                QUEEN => {
                    (dx.abs() == dy.abs() || (dx == 0) != (dy == 0))
                        && from != at
                        && self.clear(from, at)
                }
                _ => false,
            };
            if hit {
                return true;
            }
        }
        false
    }
    fn clear(&self, from: usize, to: usize) -> bool {
        let (mut x, mut y) = ((from % 8) as i32, (from / 8) as i32);
        let (tx, ty) = ((to % 8) as i32, (to / 8) as i32);
        let (dx, dy) = ((tx - x).signum(), (ty - y).signum());
        x += dx;
        y += dy;
        while (x, y) != (tx, ty) {
            let Some(i) = square(x, y) else {
                return false;
            };
            if self.cells[i] != 0 {
                return false;
            }
            x += dx;
            y += dy;
        }
        true
    }
    pub fn in_check(&self, side: i8) -> bool {
        self.cells
            .iter()
            .position(|p| *p == KING * side)
            .is_none_or(|king| self.attacked(king, -side))
    }
    pub fn legal(&self, m: Move) -> bool {
        let (from, to) = (usize::from(m.from), usize::from(m.to));
        if from >= 64 || to >= 64 || from == to {
            return false;
        }
        let piece = self.cells[from];
        let target = self.cells[to];
        if piece.signum() != self.turn || target.signum() == self.turn || target.abs() == KING {
            return false;
        }
        let (dx, dy) = (
            (to % 8) as i32 - (from % 8) as i32,
            (to / 8) as i32 - (from / 8) as i32,
        );
        let promotes = piece.abs() == PAWN && (to / 8 == 0 || to / 8 == 7);
        if promotes && ![QUEEN, ROOK, BISHOP, KNIGHT].contains(&m.promotion)
            || !promotes && m.promotion != 0
        {
            return false;
        }
        let pseudo = match piece.abs() {
            PAWN => {
                let step = -self.turn as i32;
                let ep = self.en_passant == Some(m.to)
                    && target == 0
                    && to
                        .checked_add_signed((-step * 8) as isize)
                        .filter(|i| *i < 64)
                        .is_some_and(|i| self.cells[i] == -piece);
                (dx == 0
                    && target == 0
                    && (dy == step
                        || dy == 2 * step
                            && from / 8 == if self.turn == 1 { 6 } else { 1 }
                            && self.cells[(from as i32 + step * 8) as usize] == 0))
                    || dx.abs() == 1 && dy == step && (target != 0 || ep)
            }
            KNIGHT => dx.abs() * dy.abs() == 2,
            BISHOP => dx.abs() == dy.abs() && self.clear(from, to),
            ROOK => (dx == 0) != (dy == 0) && self.clear(from, to),
            QUEEN => (dx.abs() == dy.abs() || (dx == 0) != (dy == 0)) && self.clear(from, to),
            KING => {
                if dx.abs().max(dy.abs()) == 1 {
                    true
                } else {
                    let home = if self.turn == 1 { 60 } else { 4 };
                    let (rook, bit) = if dx == 2 {
                        (home + 3, 1)
                    } else {
                        (home - 4, 2)
                    };
                    let bit = bit << if self.turn == 1 { 0 } else { 2 };
                    let transit = (from as i32 + dx.signum()) as usize;
                    if from != home
                        || dy != 0
                        || dx.abs() != 2
                        || self.castling & bit == 0
                        || self.cells[rook] != ROOK * self.turn
                        || !self.clear(from, rook)
                        || self.in_check(self.turn)
                    {
                        false
                    } else {
                        let mut p = *self;
                        p.cells[from] = 0;
                        p.cells[transit] = piece;
                        !p.attacked(transit, -self.turn)
                    }
                }
            }
            _ => false,
        };
        if !pseudo {
            return false;
        }
        let mut after = *self;
        after.apply(m);
        !after.in_check(self.turn)
    }
    fn apply(&mut self, m: Move) {
        let (from, to) = (usize::from(m.from), usize::from(m.to));
        let piece = self.cells[from];
        if piece.abs() == PAWN && self.en_passant == Some(m.to) && self.cells[to] == 0 {
            self.cells[(to as i32 + self.turn as i32 * 8) as usize] = 0;
        }
        if piece.abs() == KING {
            self.castling &= if self.turn == 1 { !3 } else { !12 };
            if from.abs_diff(to) == 2 {
                let (rook, dest) = if to > from {
                    (from + 3, from + 1)
                } else {
                    (from - 4, from - 1)
                };
                self.cells[dest] = self.cells[rook];
                self.cells[rook] = 0;
            }
        }
        for (rook, bit) in [(63, 1), (56, 2), (7, 4), (0, 8)] {
            if from == rook || to == rook {
                self.castling &= !bit;
            }
        }
        self.en_passant = if piece.abs() == PAWN && from.abs_diff(to) == 16 {
            Some(((from + to) / 2) as u8)
        } else {
            None
        };
        self.cells[to] = if m.promotion != 0 {
            m.promotion * self.turn
        } else {
            piece
        };
        self.cells[from] = 0;
        self.turn = -self.turn;
    }
    fn any_legal(&self) -> bool {
        (0..64).any(|from| {
            self.cells[from].signum() == self.turn
                && (0..64).any(|to| self.legal(self.candidate(from, to)))
        })
    }
    pub fn candidate(&self, from: usize, to: usize) -> Move {
        Move::new(
            from,
            to,
            if from < 64 && self.cells[from].abs() == PAWN && (to / 8 == 0 || to / 8 == 7) {
                QUEEN
            } else {
                0
            },
        )
    }
    fn dead_material(&self) -> bool {
        let mut knights = 0;
        let mut bishops = 0;
        let mut color = None;
        let mut same_color = true;
        for (i, p) in self.cells.iter().enumerate() {
            match p.abs() {
                0 | KING => {}
                KNIGHT => knights += 1,
                BISHOP => {
                    bishops += 1;
                    let c = (i / 8 + i % 8) % 2;
                    if color.is_some_and(|prior| prior != c) {
                        same_color = false;
                    }
                    color = Some(c);
                }
                _ => return false,
            }
        }
        knights + bishops <= 1 || knights == 0 && same_color
    }
}

// Exact packed repetition keys, not probabilistic hashes. A pawn move/capture
// resets this reversible history; the fifty-move rule bounds it to 101 entries.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Key([u8; 34]);
impl Key {
    fn of(p: &Position) -> Self {
        let mut bytes = [0; 34];
        for i in 0..64 {
            bytes[i / 2] |= ((p.cells[i] + 6) as u8) << ((i % 2) * 4);
        }
        bytes[32] = p.castling | if p.turn == 1 { 16 } else { 0 };
        bytes[33] = p
            .en_passant
            .filter(|to| {
                (0..64).any(|from| {
                    p.cells[from] == PAWN * p.turn && p.legal(Move::new(from, usize::from(*to), 0))
                })
            })
            .unwrap_or(64);
        Self(bytes)
    }
}

pub struct Board {
    pub position: Position,
    pub state: State,
    pub mode: Mode,
    pub selected: Option<usize>,
    pub promotion: i8,
    halfmoves: u8,
    history: [Key; 101],
    history_len: usize,
    cpu_index: u16,
    cpu_best: Option<Move>,
    cpu_score: i32,
}
impl Default for Board {
    fn default() -> Self {
        let position = Position::default();
        let key = Key::of(&position);
        Self {
            position,
            state: State::Playing,
            mode: Mode::Local,
            selected: None,
            promotion: QUEEN,
            halfmoves: 0,
            history: [key; 101],
            history_len: 1,
            cpu_index: 0,
            cpu_best: None,
            cpu_score: i32::MIN,
        }
    }
}
impl Board {
    pub fn cpu_turn(&self) -> bool {
        self.mode == Mode::Cpu && self.position.turn == -1 && self.state == State::Playing
    }
    pub fn toggle_mode(&mut self) {
        self.mode = self.mode.toggled();
        self.selected = None;
        self.reset_cpu();
    }
    fn reset_cpu(&mut self) {
        self.cpu_index = 0;
        self.cpu_best = None;
        self.cpu_score = i32::MIN;
    }
    pub fn play(&mut self, m: Move) -> bool {
        if self.state != State::Playing || !self.position.legal(m) {
            return false;
        }
        let irreversible = self.position.cells[usize::from(m.from)].abs() == PAWN
            || self.position.cells[usize::from(m.to)] != 0;
        self.position.apply(m);
        self.selected = None;
        self.reset_cpu();
        if irreversible {
            self.halfmoves = 0;
            self.history_len = 0;
        } else {
            self.halfmoves += 1;
        }
        let key = Key::of(&self.position);
        self.history[self.history_len] = key;
        self.history_len += 1;
        self.state = if !self.position.any_legal() {
            if self.position.in_check(self.position.turn) {
                State::Mate(-self.position.turn)
            } else {
                State::Stalemate
            }
        } else if self.halfmoves >= 100 {
            State::FiftyMove
        } else if self.history[..self.history_len]
            .iter()
            .filter(|k| **k == key)
            .count()
            >= 3
        {
            State::Repetition
        } else if self.position.dead_material() {
            State::Material
        } else {
            State::Playing
        };
        true
    }
    pub fn select(&mut self, at: usize) -> &'static str {
        if at >= 64 || self.cpu_turn() || self.state != State::Playing {
            return "";
        }
        if let Some(from) = self.selected {
            let mut m = self.position.candidate(from, at);
            if m.promotion != 0 {
                m.promotion = self.promotion;
            }
            if self.play(m) {
                return "";
            }
        }
        if self.position.cells[at].signum() == self.position.turn {
            self.selected = Some(at);
            "Choose a legal destination"
        } else {
            "Illegal move"
        }
    }
    pub fn cpu_tick(&mut self) -> bool {
        if !self.cpu_turn() {
            return false;
        }
        for _ in 0..128 {
            let i = usize::from(self.cpu_index);
            let m = self.position.candidate(i / 64, i % 64);
            if self.position.legal(m) {
                let mut after = self.position;
                after.apply(m);
                let piece = self.position.cells[usize::from(m.from)].abs();
                let value = |p: i8| [0, 100, 320, 330, 500, 900, 20000][p.unsigned_abs() as usize];
                let mut score = value(self.position.cells[usize::from(m.to)]) * 10
                    + if m.promotion != 0 { 8000 } else { 0 }
                    + if after.in_check(after.turn) { 25 } else { 0 }
                    + 7
                    - ((m.to % 8) as i32 * 2 - 7).abs();
                if after.attacked(usize::from(m.to), after.turn) {
                    score -= value(piece) * 8;
                }
                if score > self.cpu_score {
                    self.cpu_score = score;
                    self.cpu_best = Some(m);
                }
            }
            self.cpu_index += 1;
            if self.cpu_index == 4096 {
                if let Some(best) = self.cpu_best {
                    return self.play(best);
                }
                self.state = if self.position.in_check(self.position.turn) {
                    State::Mate(-self.position.turn)
                } else {
                    State::Stalemate
                };
                self.reset_cpu();
                return true;
            }
        }
        false
    }
    pub fn status(&self) -> &'static str {
        match self.state {
            State::Mate(1) => "WHITE WINS - MATE",
            State::Mate(_) => "BLACK WINS - MATE",
            State::Stalemate => "DRAW - STALEMATE",
            State::FiftyMove => "DRAW - 50 MOVES",
            State::Repetition => "DRAW - REPETITION",
            State::Material => "DRAW - MATERIAL",
            State::Playing if self.position.in_check(self.position.turn) => {
                if self.position.turn == 1 {
                    "WHITE IN CHECK"
                } else {
                    "BLACK IN CHECK"
                }
            }
            State::Playing if self.cpu_turn() => "BLACK CPU THINKING",
            State::Playing if self.position.turn == 1 => "WHITE TO MOVE",
            State::Playing => "BLACK TO MOVE",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn empty() -> Position {
        let mut p = Position {
            cells: [0; 64],
            turn: 1,
            castling: 0,
            en_passant: None,
        };
        p.cells[60] = KING;
        p.cells[4] = -KING;
        p
    }
    fn go(b: &mut Board, from: usize, to: usize) {
        assert!(b.play(b.position.candidate(from, to)), "{from}-{to}");
    }
    #[test]
    fn opening_pin_king_safety_and_no_king_capture() {
        let p = Position::default();
        assert_eq!(
            (0..64)
                .flat_map(|f| (0..64).map(move |t| (f, t)))
                .filter(|(f, t)| p.legal(p.candidate(*f, *t)))
                .count(),
            20
        );
        let mut p = empty();
        p.cells[52] = ROOK;
        p.cells[12] = -ROOK;
        assert!(!p.legal(Move::new(52, 51, 0)));
        assert!(p.legal(Move::new(52, 12, 0)));
        p.cells[52] = QUEEN;
        assert!(!p.legal(Move::new(52, 4, 0)));
        assert!(!p.legal(Move::new(60, 59, QUEEN)));
    }
    #[test]
    fn castling_requires_rights_rook_safe_transit_and_destination() {
        let mut p = empty();
        p.castling = 3;
        p.cells[63] = ROOK;
        p.cells[56] = ROOK;
        assert!(p.legal(Move::new(60, 62, 0)));
        assert!(p.legal(Move::new(60, 58, 0)));
        let mut after = p;
        after.apply(Move::new(60, 62, 0));
        assert_eq!(
            (
                after.cells[62],
                after.cells[61],
                after.cells[63],
                after.castling
            ),
            (KING, ROOK, 0, 0)
        );
        p.cells[5] = -ROOK;
        assert!(!p.legal(Move::new(60, 62, 0)));
        p.cells[5] = 0;
        p.cells[6] = -ROOK;
        assert!(!p.legal(Move::new(60, 62, 0)));
        p.cells[6] = 0;
        p.cells[63] = 0;
        assert!(!p.legal(Move::new(60, 62, 0)));
    }
    #[test]
    fn en_passant_expires_and_cannot_expose_king() {
        let mut b = Board::default();
        for (f, t) in [(52, 36), (8, 16), (36, 28), (11, 27)] {
            go(&mut b, f, t);
        }
        assert!(b.position.legal(Move::new(28, 19, 0)));
        go(&mut b, 28, 19);
        assert_eq!(b.position.cells[27], 0);
        let mut p = empty();
        p.cells[60] = 0;
        p.cells[24] = KING;
        p.cells[28] = PAWN;
        p.cells[27] = -PAWN;
        p.cells[31] = -ROOK;
        p.en_passant = Some(19);
        assert!(!p.legal(Move::new(28, 19, 0)));
        let mut p = b.position;
        p.apply(Move::new(4, 5, 0));
        assert_eq!(p.en_passant, None);
    }
    #[test]
    fn promotions_mate_stalemate_and_repetition() {
        let mut p = empty();
        p.cells[8] = PAWN;
        for promotion in [QUEEN, ROOK, BISHOP, KNIGHT] {
            assert!(p.legal(Move::new(8, 0, promotion)));
            let mut after = p;
            after.apply(Move::new(8, 0, promotion));
            assert_eq!(after.cells[0], promotion);
        }
        assert!(!p.legal(Move::new(8, 0, 0)));
        let mut b = Board::default();
        for (f, t) in [(53, 45), (12, 28), (54, 38), (3, 39)] {
            go(&mut b, f, t);
        }
        assert_eq!(b.state, State::Mate(-1));
        assert!(!b.play(Move::new(48, 40, 0)));
        let mut p = empty();
        p.cells[4] = 0;
        p.cells[0] = -KING;
        p.cells[60] = 0;
        p.cells[18] = KING;
        p.cells[17] = QUEEN;
        p.turn = -1;
        assert!(!p.any_legal());
        assert!(!p.in_check(-1));
        let mut b = Board::default();
        for _ in 0..2 {
            for (f, t) in [(62, 45), (6, 21), (45, 62), (21, 6)] {
                go(&mut b, f, t);
            }
        }
        assert_eq!(b.state, State::Repetition);
    }
    #[test]
    fn cpu_is_incremental_legal_and_mode_can_interrupt() {
        let mut b = Board::default();
        b.toggle_mode();
        go(&mut b, 52, 36);
        let before = b.position;
        assert!(!b.cpu_tick());
        assert_eq!(b.cpu_index, 128);
        assert_eq!(b.position, before);
        b.toggle_mode();
        assert!(!b.cpu_tick());
        assert_eq!(b.position, before);
        b.toggle_mode();
        let mut moved = false;
        for _ in 0..32 {
            moved |= b.cpu_tick();
        }
        assert!(moved);
        assert_eq!(b.position.turn, 1);
        assert!(!b.position.in_check(-1));
        assert!((0..4096)
            .map(|i| before.candidate(i / 64, i % 64))
            .any(|m| {
                if !before.legal(m) {
                    return false;
                }
                let mut p = before;
                p.apply(m);
                p == b.position
            }));
        for _ in 0..20 {
            let p = b.position;
            let m = (0..4096)
                .map(|i| p.candidate(i / 64, i % 64))
                .find(|m| p.legal(*m));
            let Some(m) = m else {
                break;
            };
            if !b.play(m) || b.state != State::Playing {
                break;
            }
            let before = b.position;
            for _ in 0..32 {
                b.cpu_tick();
            }
            assert_ne!(b.position, before);
            assert!(!b.position.in_check(-1));
            assert!((0..4096)
                .map(|i| before.candidate(i / 64, i % 64))
                .any(|m| {
                    if !before.legal(m) {
                        return false;
                    }
                    let mut p = before;
                    p.apply(m);
                    p == b.position
                }));
        }
    }
    #[test]
    fn opening_perft_exercises_legal_generation_at_three_plies() {
        fn count(p: Position, depth: u8) -> u32 {
            if depth == 0 {
                return 1;
            }
            let mut total = 0;
            for from in 0..64 {
                if p.cells[from].signum() != p.turn {
                    continue;
                }
                for to in 0..64 {
                    let m = p.candidate(from, to);
                    if p.legal(m) {
                        let mut next = p;
                        next.apply(m);
                        total += count(next, depth - 1);
                    }
                }
            }
            total
        }
        assert_eq!(count(Position::default(), 2), 400);
        assert_eq!(count(Position::default(), 3), 8902);
    }
    #[test]
    fn rook_rights_captures_fifty_move_and_material_draws() {
        let mut p = empty();
        p.castling = 15;
        p.cells[63] = ROOK;
        p.cells[7] = -ROOK;
        assert!(p.legal(Move::new(63, 7, 0)));
        p.apply(Move::new(63, 7, 0));
        assert_eq!(p.castling & 5, 0);
        let mut b = Board::default();
        b.halfmoves = 99;
        go(&mut b, 62, 45);
        assert_eq!(b.state, State::FiftyMove);
        let mut b = Board::default();
        b.position = empty();
        b.position.cells[52] = BISHOP;
        assert!(b.play(Move::new(52, 43, 0)));
        assert_eq!(b.state, State::Material);
    }
}
