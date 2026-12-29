//! English/American 8x8 checkers: forward-only men, compulsory captures,
//! step kings, compulsory chains; crowning ends the turn (no flying kings).
use crate::board_games::Mode;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Playing,
    Won(i8),
    Draw,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Position {
    pub cells: [i8; 64],
    pub turn: i8,
    pub chain: Option<usize>,
}
impl Default for Position {
    fn default() -> Self {
        let mut cells = [0; 64];
        for (i, p) in cells.iter_mut().enumerate() {
            if (i / 8 + i % 8) % 2 == 1 {
                if i < 24 {
                    *p = -1;
                }
                if i >= 40 {
                    *p = 1;
                }
            }
        }
        Self {
            cells,
            turn: 1,
            chain: None,
        }
    }
}
impl Position {
    fn step(&self, from: usize, to: usize) -> Option<Option<usize>> {
        if from >= 64
            || to >= 64
            || self.cells[from].signum() != self.turn
            || self.cells[to] != 0
            || (to / 8 + to % 8) % 2 != 1
        {
            return None;
        }
        let (dx, dy) = (
            (to % 8) as i32 - (from % 8) as i32,
            (to / 8) as i32 - (from / 8) as i32,
        );
        if dx.abs() != dy.abs()
            || ![1, 2].contains(&dx.abs())
            || self.cells[from].abs() == 1 && dy.signum() != -self.turn as i32
        {
            return None;
        }
        if dx.abs() == 1 {
            return Some(None);
        }
        let mid = ((from / 8 + to / 8) / 2) * 8 + (from % 8 + to % 8) / 2;
        (self.cells[mid].signum() == -self.turn).then_some(Some(mid))
    }
    fn has_capture(&self, from: usize) -> bool {
        if from >= 64 || self.cells[from].signum() != self.turn {
            return false;
        }
        for dy in [-2, 2] {
            for dx in [-2, 2] {
                let (x, y) = ((from % 8) as i32 + dx, (from / 8) as i32 + dy);
                if (0..8).contains(&x)
                    && (0..8).contains(&y)
                    && self
                        .step(from, (y * 8 + x) as usize)
                        .is_some_and(|m| m.is_some())
                {
                    return true;
                }
            }
        }
        false
    }
    pub fn capture_required(&self) -> bool {
        self.chain.is_some() || (0..64).any(|from| self.has_capture(from))
    }
    fn legal_with(&self, from: usize, to: usize, capture: bool) -> bool {
        if self.chain.is_some_and(|forced| forced != from) {
            return false;
        }
        self.step(from, to)
            .is_some_and(|mid| !capture || mid.is_some())
    }
    pub fn legal(&self, from: usize, to: usize) -> bool {
        self.legal_with(from, to, self.capture_required())
    }
    fn any_move(&self) -> bool {
        let capture = self.capture_required();
        (0..64).any(|f| {
            self.cells[f].signum() == self.turn && (0..64).any(|t| self.legal_with(f, t, capture))
        })
    }
}

pub struct Board {
    pub position: Position,
    pub state: State,
    pub mode: Mode,
    pub selected: Option<usize>,
    quiet: u8,
    cpu_index: u16,
    cpu_best: Option<(usize, usize)>,
    cpu_score: i32,
}
impl Default for Board {
    fn default() -> Self {
        Self {
            position: Position::default(),
            state: State::Playing,
            mode: Mode::Local,
            selected: None,
            quiet: 0,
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
    fn reset_cpu(&mut self) {
        self.cpu_index = 0;
        self.cpu_best = None;
        self.cpu_score = i32::MIN;
    }
    pub fn toggle_mode(&mut self) {
        self.mode = self.mode.toggled();
        self.selected = self.position.chain;
        self.reset_cpu();
    }
    pub fn play(&mut self, from: usize, to: usize) -> bool {
        if self.state != State::Playing || !self.position.legal(from, to) {
            return false;
        }
        let p = &mut self.position;
        let mid = p.step(from, to).unwrap();
        let piece = p.cells[from];
        p.cells[to] = piece;
        p.cells[from] = 0;
        if let Some(mid) = mid {
            p.cells[mid] = 0;
        }
        let crown = piece.abs() == 1 && (to / 8 == 0 || to / 8 == 7);
        if crown {
            p.cells[to] = 2 * p.turn;
        }
        self.quiet = if mid.is_some() || piece.abs() == 1 {
            0
        } else {
            self.quiet + 1
        };
        if mid.is_some() && !crown && p.has_capture(to) {
            p.chain = Some(to);
            self.selected = Some(to);
        } else {
            p.chain = None;
            self.selected = None;
            p.turn = -p.turn;
            if !p.any_move() {
                self.state = State::Won(-p.turn);
            } else if self.quiet >= 80 {
                self.state = State::Draw;
            }
        }
        self.reset_cpu();
        true
    }
    pub fn select(&mut self, at: usize) -> &'static str {
        if at >= 64 || self.cpu_turn() || self.state != State::Playing {
            return "";
        }
        if let Some(from) = self.selected {
            if self.play(from, at) {
                return "";
            }
        }
        if self.position.cells[at].signum() == self.position.turn
            && self.position.chain.is_none_or(|forced| forced == at)
        {
            self.selected = Some(at);
            "Choose a destination"
        } else if self.position.chain.is_some() {
            "Continue the capture chain"
        } else if self.position.capture_required() {
            "Capture is compulsory"
        } else {
            "Illegal move"
        }
    }
    pub fn cpu_tick(&mut self) -> bool {
        if !self.cpu_turn() {
            return false;
        }
        let capture = self.position.capture_required();
        for _ in 0..128 {
            let i = usize::from(self.cpu_index);
            let (f, t) = (i / 64, i % 64);
            if self.position.legal_with(f, t, capture) {
                let score = if self.position.step(f, t).unwrap().is_some() {
                    100
                } else {
                    0
                } + if t / 8 == 7 { 30 } else { 0 }
                    + (t / 8) as i32
                    + 7
                    - (t % 8) as i32;
                if score > self.cpu_score {
                    self.cpu_score = score;
                    self.cpu_best = Some((f, t));
                }
            }
            self.cpu_index += 1;
            if self.cpu_index == 4096 {
                if let Some((f, t)) = self.cpu_best {
                    return self.play(f, t);
                }
                self.state = State::Won(-self.position.turn);
                self.reset_cpu();
                return true;
            }
        }
        false
    }
    pub fn status(&self) -> &'static str {
        match self.state {
            State::Won(1) => "WHITE WINS",
            State::Won(_) => "BLACK WINS",
            State::Draw => "DRAW - 40 QUIET MOVES",
            _ if self.cpu_turn() => "BLACK CPU THINKING",
            _ if self.position.chain.is_some() => "CONTINUE CAPTURE",
            _ if self.position.turn == 1 => "WHITE TO MOVE",
            _ => "BLACK TO MOVE",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn empty() -> Board {
        let mut b = Board::default();
        b.position.cells = [0; 64];
        b
    }
    #[test]
    fn compulsory_capture_chain_and_crowning_ends_turn() {
        let mut b = empty();
        b.position.cells[40] = 1;
        b.position.cells[44] = 1;
        b.position.cells[33] = -1;
        b.position.cells[19] = -1;
        b.position.cells[7] = -1;
        assert!(!b.play(44, 35));
        assert!(b.play(40, 26));
        assert_eq!(b.position.chain, Some(26));
        assert!(!b.play(44, 35));
        assert!(b.play(26, 12));
        assert_eq!(b.position.turn, -1);
        assert_eq!(b.position.cells[19], 0);
        let mut b = empty();
        b.position.cells[17] = 1;
        b.position.cells[10] = -1;
        b.position.cells[12] = -1;
        assert!(b.play(17, 3));
        assert_eq!(b.position.cells[3], 2);
        assert_eq!(b.position.chain, None);
        assert_eq!(b.position.turn, -1);
    }
    #[test]
    fn men_cannot_capture_backwards_kings_step_no_wrap_and_blocked_loses() {
        let mut b = empty();
        b.position.cells[26] = 1;
        b.position.cells[35] = -1;
        assert!(!b.play(26, 44));
        b.position.cells[26] = 2;
        assert!(b.play(26, 44));
        assert_eq!(b.state, State::Won(1));
        let p = Position::default();
        assert!(!p.legal(40, 31));
        assert!(!p.legal(40, 13));
        let mut b = empty();
        b.position.cells[17] = 1;
        b.position.cells[0] = -1;
        assert!(b.play(17, 8));
        assert_eq!(b.state, State::Won(1));
    }
    #[test]
    fn cpu_legal_compulsory_moves_are_bounded_and_interruptible() {
        let mut b = Board::default();
        b.toggle_mode();
        assert!(b.play(40, 33));
        let before = b.position;
        assert!(!b.cpu_tick());
        assert_eq!(b.position, before);
        b.toggle_mode();
        assert!(!b.cpu_tick());
        assert_eq!(b.position, before);
        b.toggle_mode();
        for _ in 0..32 {
            b.cpu_tick();
        }
        assert_eq!(b.position.turn, 1);
        for _ in 0..30 {
            let p = b.position;
            let m = (0..4096)
                .map(|i| (i / 64, i % 64))
                .find(|(f, t)| p.legal(*f, *t));
            let Some((f, t)) = m else {
                break;
            };
            if !b.play(f, t) || b.state != State::Playing {
                break;
            }
            while b.cpu_turn() {
                let p = b.position;
                for _ in 0..32 {
                    b.cpu_tick();
                }
                assert_ne!(b.position, p);
                assert!((0..4096).map(|i| (i / 64, i % 64)).any(|(f, t)| {
                    if !p.legal(f, t) {
                        return false;
                    }
                    let mut candidate = Board::default();
                    candidate.position = p;
                    candidate.play(f, t) && candidate.position == b.position
                }));
            }
        }
    }
    #[test]
    fn cpu_must_complete_each_capture_and_cannot_take_a_quiet_move() {
        let mut b = empty();
        b.position.turn = -1;
        b.mode = Mode::Cpu;
        b.position.cells[17] = -1;
        b.position.cells[49] = -1;
        b.position.cells[26] = 1;
        b.position.cells[44] = 1;
        b.position.cells[62] = 1;
        for _ in 0..32 {
            b.cpu_tick();
        }
        assert_eq!(b.position.chain, Some(35));
        assert_eq!(b.position.cells[26], 0);
        assert_eq!(b.position.cells[49], -1);
        for _ in 0..32 {
            b.cpu_tick();
        }
        assert_eq!(b.position.cells[44], 0);
        assert_eq!(b.position.cells[53], -1);
        assert_eq!(b.position.turn, 1);
    }
}
