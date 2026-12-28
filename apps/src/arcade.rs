//! Native game clients sharing the desktop's bounded painter/input contract.
use crate::{
    board_games::{self as shared, Connect4, ConnectState, Direction, MoveError, Snake},
    breakout, defense, game2048,
    graphical_games::{
        number, number_size, rect, toolbar, toolbar_key, GameKey, Painter, ACCENT, BACK, INK,
    },
    match3,
    mines::State,
    sokoban, sudoku,
    wm::Rect,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Snake,
    Sokoban,
    Breakout,
    Tiles,
    Connect4,
    Sudoku,
    Prism,
    Defense,
}
impl Kind {
    pub const ALL: [Self; 8] = [
        Self::Snake,
        Self::Sokoban,
        Self::Breakout,
        Self::Tiles,
        Self::Connect4,
        Self::Sudoku,
        Self::Prism,
        Self::Defense,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Snake => "Snake",
            Self::Sokoban => "Sokoban",
            Self::Breakout => "Breakout",
            Self::Tiles => "2048",
            Self::Connect4 => "Connect 4",
            Self::Sudoku => "Sudoku",
            Self::Prism => "Prism Grove",
            Self::Defense => "Rampart Vale",
        }
    }
    pub fn slug(self) -> &'static str {
        match self {
            Self::Snake => "snake",
            Self::Sokoban => "sokoban",
            Self::Breakout => "breakout",
            Self::Tiles => "2048",
            Self::Connect4 => "connect4",
            Self::Sudoku => "sudoku",
            Self::Prism => "prism",
            Self::Defense => "defense",
        }
    }
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.slug() == text)
    }
}

pub enum Game {
    Snake(Snake),
    Sokoban(sokoban::Board),
    Breakout(breakout::Board),
    Tiles(game2048::Board),
    Connect4(Connect4),
    Sudoku(sudoku::Board),
    Prism(match3::Board),
    Defense(defense::Board),
}

pub struct Arcade {
    pub kind: Kind,
    pub game: Game,
    pub paused: bool,
    pub cursor: usize,
    pub notes: [u16; 81],
    pub notes_mode: bool,
    pub notice: &'static str,
    pub swap_from: Option<usize>,
    random: game2048::Random,
    last_tick: u64,
}

struct Saved<T> {
    model: T,
    paused: bool,
    cursor: usize,
    notice: &'static str,
    random: game2048::Random,
}
impl<T> Saved<T> {
    fn restore(self, kind: Kind, wrap: impl FnOnce(T) -> Game, now: u64) -> Arcade {
        Arcade {
            kind,
            game: wrap(self.model),
            paused: self.paused,
            cursor: self.cursor,
            notes: [0; 81],
            notes_mode: false,
            notice: self.notice,
            swap_from: None,
            random: self.random,
            last_tick: now,
        }
    }
}

/// Typed slots keep every game's actual state without an array of the largest enum.
pub struct SavedGames {
    snake: Option<Saved<Snake>>,
    sokoban: Option<Saved<sokoban::Board>>,
    breakout: Option<Saved<breakout::Board>>,
    tiles: Option<Saved<game2048::Board>>,
    connect4: Option<Saved<Connect4>>,
    sudoku: Option<Saved<sudoku::Board>>,
    prism: Option<Saved<match3::Board>>,
    defense: Option<Saved<defense::Board>>,
    notes: [u16; 81],
    notes_mode: bool,
    swap_from: Option<usize>,
}
impl Default for SavedGames {
    fn default() -> Self {
        Self {
            snake: None,
            sokoban: None,
            breakout: None,
            tiles: None,
            connect4: None,
            sudoku: None,
            prism: None,
            defense: None,
            notes: [0; 81],
            notes_mode: false,
            swap_from: None,
        }
    }
}
impl SavedGames {
    pub fn park(&mut self, a: Arcade) {
        if a.kind == Kind::Sudoku {
            self.notes = a.notes;
            self.notes_mode = a.notes_mode;
        }
        if a.kind == Kind::Prism {
            self.swap_from = a.swap_from;
        }
        match a.game {
            Game::Snake(model) => {
                self.snake = Some(Saved {
                    model,
                    paused: a.paused,
                    cursor: a.cursor,
                    notice: a.notice,
                    random: a.random,
                })
            }
            Game::Sokoban(model) => {
                self.sokoban = Some(Saved {
                    model,
                    paused: a.paused,
                    cursor: a.cursor,
                    notice: a.notice,
                    random: a.random,
                })
            }
            Game::Breakout(model) => {
                self.breakout = Some(Saved {
                    model,
                    paused: a.paused,
                    cursor: a.cursor,
                    notice: a.notice,
                    random: a.random,
                })
            }
            Game::Tiles(model) => {
                self.tiles = Some(Saved {
                    model,
                    paused: a.paused,
                    cursor: a.cursor,
                    notice: a.notice,
                    random: a.random,
                })
            }
            Game::Connect4(model) => {
                self.connect4 = Some(Saved {
                    model,
                    paused: a.paused,
                    cursor: a.cursor,
                    notice: a.notice,
                    random: a.random,
                })
            }
            Game::Sudoku(model) => {
                self.sudoku = Some(Saved {
                    model,
                    paused: a.paused,
                    cursor: a.cursor,
                    notice: a.notice,
                    random: a.random,
                })
            }
            Game::Prism(model) => {
                self.prism = Some(Saved {
                    model,
                    paused: a.paused,
                    cursor: a.cursor,
                    notice: a.notice,
                    random: a.random,
                })
            }
            Game::Defense(model) => {
                self.defense = Some(Saved {
                    model,
                    paused: a.paused,
                    cursor: a.cursor,
                    notice: a.notice,
                    random: a.random,
                })
            }
        }
    }
    pub fn restore(&mut self, kind: Kind, now: u64) -> (Arcade, bool) {
        let saved = match kind {
            Kind::Snake => self.snake.take().map(|s| s.restore(kind, Game::Snake, now)),
            Kind::Sokoban => self
                .sokoban
                .take()
                .map(|s| s.restore(kind, Game::Sokoban, now)),
            Kind::Breakout => self
                .breakout
                .take()
                .map(|s| s.restore(kind, Game::Breakout, now)),
            Kind::Tiles => self.tiles.take().map(|s| s.restore(kind, Game::Tiles, now)),
            Kind::Connect4 => self
                .connect4
                .take()
                .map(|s| s.restore(kind, Game::Connect4, now)),
            Kind::Sudoku => self
                .sudoku
                .take()
                .map(|s| s.restore(kind, Game::Sudoku, now)),
            Kind::Prism => self.prism.take().map(|s| s.restore(kind, Game::Prism, now)),
            Kind::Defense => self
                .defense
                .take()
                .map(|s| s.restore(kind, Game::Defense, now)),
        };
        let retained = saved.is_some();
        let mut game = saved.unwrap_or_else(|| Arcade::new(kind, now));
        if retained && kind == Kind::Sudoku {
            game.notes = self.notes;
            game.notes_mode = self.notes_mode;
        }
        if retained && kind == Kind::Prism {
            game.swap_from = self.swap_from;
        }
        (game, retained)
    }
}

fn direction(key: GameKey) -> Option<Direction> {
    match key {
        GameKey::Left => Some(Direction::Left),
        GameKey::Right => Some(Direction::Right),
        GameKey::Up => Some(Direction::Up),
        GameKey::Down => Some(Direction::Down),
        _ => None,
    }
}

pub const PRISM_COLORS: [u32; 6] = [0x57d8c3, 0xf9b75e, 0xf77777, 0x8fa9ff, 0xeb8adc, 0xa1d7f0];

fn draw_gem(p: &mut impl Painter, r: Rect, kind: u8, color: u32) {
    match kind % 3 {
        0 => {
            for band in 0..8 {
                let inset = (3 - band.min(7 - band)) * r.w / 8;
                p.fill(
                    rect(
                        r.x + inset,
                        r.y + band * r.h / 8,
                        r.w - inset * 2,
                        (r.h / 8).max(1),
                    ),
                    color,
                );
            }
        }
        1 => p.fill(r, color),
        _ => {
            p.fill(rect(r.x + r.w / 4, r.y, r.w / 2, r.h), color);
            p.fill(rect(r.x, r.y + r.h / 4, r.w, r.h / 2), color);
        }
    }
    p.fill(rect(r.x + r.w / 3, r.y + r.h / 4, r.w / 3, 2), 0xf5f8ff);
}

fn defense_notice(result: Result<(), defense::BuildError>) -> &'static str {
    match result {
        Ok(()) => "Archer placed",
        Err(defense::BuildError::InvalidCell) => "Outside the valley",
        Err(defense::BuildError::Road) => "Road - keep the route clear",
        Err(defense::BuildError::Rock) => "Rock - cannot build here",
        Err(defense::BuildError::Occupied) => "A defense is already here",
        Err(defense::BuildError::NoGold) => "Need 30 gold",
        Err(defense::BuildError::Full) => "Six defenses maximum",
        Err(defense::BuildError::Finished) => "The battle is finished",
    }
}

impl Arcade {
    pub fn new(kind: Kind, now: u64) -> Self {
        let mut random = game2048::Random::new(now);
        let game = match kind {
            Kind::Snake => Game::Snake(Snake::new(&mut random)),
            Kind::Sokoban => Game::Sokoban(sokoban::Board::new(0)),
            Kind::Breakout => Game::Breakout(breakout::Board::default()),
            Kind::Tiles => Game::Tiles(game2048::Board::new(&mut random)),
            Kind::Connect4 => Game::Connect4(Connect4::default()),
            Kind::Sudoku => Game::Sudoku(sudoku::Board::default()),
            Kind::Prism => Game::Prism(match3::Board::new(&mut random)),
            Kind::Defense => Game::Defense(defense::Board::default()),
        };
        Self {
            kind,
            game,
            paused: kind == Kind::Snake,
            cursor: 0,
            notes: [0; 81],
            notes_mode: false,
            notice: "",
            swap_from: None,
            random,
            last_tick: now,
        }
    }
    pub fn finished(&self) -> bool {
        match &self.game {
            Game::Snake(b) => b.state != State::Playing,
            Game::Sokoban(b) => b.won,
            Game::Breakout(b) => b.won || b.lost,
            Game::Tiles(b) => b.won() || b.lost(),
            Game::Connect4(b) => b.state != ConnectState::Playing,
            Game::Sudoku(b) => b.complete(),
            Game::Prism(b) => b.state != match3::State::Playing,
            Game::Defense(b) => matches!(b.state, defense::State::Won | defense::State::Lost),
        }
    }
    pub fn restart(&mut self, now: u64) {
        let level = match &self.game {
            Game::Sokoban(b) => b.level,
            _ => 0,
        };
        *self = Self::new(self.kind, now);
        if let Game::Sokoban(b) = &mut self.game {
            *b = sokoban::Board::new(level);
        }
    }
    pub fn tick(&mut self, now: u64) -> bool {
        let elapsed = now.saturating_sub(self.last_tick);
        if self.paused || self.finished() {
            self.last_tick = now;
            return false;
        }
        match &mut self.game {
            Game::Snake(b) if elapsed >= 180 => {
                b.tick(&mut self.random);
                self.last_tick = now;
                true
            }
            Game::Breakout(b) if elapsed >= 16 && !b.serving => {
                for _ in 0..(elapsed / 16).min(4) {
                    b.tick();
                }
                self.last_tick = now;
                true
            }
            Game::Prism(b) if elapsed >= 150 && b.phase != match3::Phase::Idle => {
                self.last_tick = now;
                b.advance(&mut self.random)
            }
            Game::Defense(b) if elapsed >= 100 && b.state == defense::State::Playing => {
                self.last_tick = now;
                for _ in 0..(elapsed / 100).min(4) {
                    b.tick();
                }
                true
            }
            _ => false,
        }
    }
    pub fn key(&mut self, key: GameKey, now: u64) -> bool {
        if matches!(key, GameKey::Restart) {
            self.restart(now);
            return true;
        }
        if matches!(key, GameKey::Pause) && !self.finished() {
            self.paused = !self.paused;
            self.last_tick = now;
            return true;
        }
        if self.kind == Kind::Snake && self.paused && matches!(key, GameKey::Reveal | GameKey::Drop)
        {
            self.paused = false;
            self.last_tick = now;
            return true;
        }
        if !self.paused {
            if let Game::Sokoban(b) = &mut self.game {
                if matches!(key, GameKey::Undo) {
                    return b.undo();
                }
                if matches!(key, GameKey::Next) && b.won && b.level + 1 < sokoban::LEVELS {
                    *b = sokoban::Board::new(b.level + 1);
                    return true;
                }
            }
        }
        if self.paused || self.finished() {
            return false;
        }
        let dir = direction(key);
        match &mut self.game {
            Game::Defense(b) => {
                if let Some(dir) = dir {
                    if let Some(next) = dir.move_cell(self.cursor, defense::WIDTH, defense::HEIGHT)
                    {
                        self.cursor = next;
                        return true;
                    }
                    return false;
                }
                match key {
                    GameKey::Drop => {
                        if b.begin() {
                            self.last_tick = now;
                            self.notice = "";
                            true
                        } else {
                            false
                        }
                    }
                    GameKey::Reveal => {
                        self.notice = defense_notice(b.place(self.cursor));
                        true
                    }
                    _ => false,
                }
            }
            Game::Snake(b) => {
                if let Some(dir) = dir {
                    b.turn(dir);
                    true
                } else {
                    false
                }
            }
            Game::Sokoban(b) => dir.is_some_and(|dir| b.step(dir)),
            Game::Breakout(b) => match key {
                GameKey::Left => {
                    b.move_paddle(b.paddle - 24);
                    true
                }
                GameKey::Right => {
                    b.move_paddle(b.paddle + 24);
                    true
                }
                GameKey::Reveal | GameKey::Drop => {
                    b.launch();
                    self.last_tick = now;
                    true
                }
                _ => false,
            },
            Game::Tiles(b) => {
                if let Some(dir) = dir {
                    let dir = match dir {
                        Direction::Left => game2048::Direction::Left,
                        Direction::Right => game2048::Direction::Right,
                        Direction::Up => game2048::Direction::Up,
                        Direction::Down => game2048::Direction::Down,
                    };
                    if b.slide(dir) {
                        b.spawn(&mut self.random);
                        true
                    } else {
                        false
                    }
                } else {
                    false
                }
            }
            Game::Connect4(b) => match key {
                GameKey::Left if self.cursor > 0 => {
                    self.cursor -= 1;
                    true
                }
                GameKey::Right if self.cursor + 1 < shared::CONNECT_WIDTH => {
                    self.cursor += 1;
                    true
                }
                GameKey::Reveal | GameKey::Drop => {
                    match b.drop_piece(self.cursor) {
                        Ok(_) => self.notice = "",
                        Err(MoveError::FullColumn) => self.notice = "Column full",
                        Err(MoveError::InvalidColumn) => self.notice = "Invalid column",
                        Err(MoveError::Finished) => self.notice = "Game finished",
                    }
                    true
                }
                _ => false,
            },
            Game::Sudoku(b) => {
                if let Some(dir) = dir {
                    if let Some(next) = dir.move_cell(self.cursor, 9, 9) {
                        self.cursor = next;
                        return true;
                    }
                    return false;
                }
                match key {
                    GameKey::Notes => {
                        self.notes_mode = !self.notes_mode;
                        true
                    }
                    GameKey::Digit(d)
                        if (1..=9).contains(&d) && sudoku::PUZZLE[self.cursor] == b'0' =>
                    {
                        if self.notes_mode && b.cells[self.cursor] == 0 {
                            self.notes[self.cursor] ^= 1 << d;
                        } else if !self.notes_mode {
                            b.set(self.cursor, d);
                            self.notes[self.cursor] = 0;
                        }
                        true
                    }
                    GameKey::Erase if sudoku::PUZZLE[self.cursor] == b'0' => {
                        b.set(self.cursor, 0);
                        self.notes[self.cursor] = 0;
                        true
                    }
                    _ => false,
                }
            }
            Game::Prism(b) => {
                if b.phase != match3::Phase::Idle {
                    return false;
                }
                if let Some(dir) = dir {
                    if let Some(next) = dir.move_cell(self.cursor, 8, 8) {
                        self.cursor = next;
                        return true;
                    }
                    return false;
                }
                match key {
                    GameKey::Erase => {
                        self.swap_from = None;
                        self.notice = "";
                        true
                    }
                    GameKey::Reveal | GameKey::Drop => {
                        if let Some(from) = self.swap_from {
                            if from == self.cursor {
                                self.swap_from = None;
                                self.notice = "";
                            } else {
                                match b.swap(from, self.cursor) {
                                    Ok(()) => {
                                        self.swap_from = None;
                                        self.notice = "";
                                        self.last_tick = now;
                                    }
                                    Err(match3::SwapError::NoMatch) => {
                                        self.notice = "No match - no move spent"
                                    }
                                    Err(match3::SwapError::NotAdjacent) => {
                                        self.notice = "Choose an adjacent gem"
                                    }
                                    Err(_) => self.notice = "Board is not ready",
                                }
                            }
                        } else {
                            self.swap_from = Some(self.cursor);
                            self.notice = "Choose an adjacent gem";
                        }
                        true
                    }
                    _ => false,
                }
            }
        }
    }
    pub fn layout(&self, r: Rect) -> Option<(Rect, i32)> {
        let (cols, rows, max) = match self.kind {
            Kind::Snake => (24, 14, 24),
            Kind::Sokoban => (10, 8, 40),
            Kind::Tiles => (4, 4, 76),
            Kind::Connect4 => (7, 6, 48),
            Kind::Sudoku => (9, 9, 32),
            Kind::Prism => (8, 8, 40),
            Kind::Defense => (0, 0, 0),
            Kind::Breakout => (0, 0, 0),
        };
        if self.kind == Kind::Defense {
            let cell = ((r.w - 16) / 18).min((r.h - 188) / 9).min(28);
            return (cell >= 20).then(|| (rect(r.x + 8, r.y + 64, cell * 18, cell * 9 + 48), cell));
        }
        if self.kind == Kind::Breakout {
            let width = (r.w - 16).min(480).min((r.h - 140) * 480 / 300);
            return (width >= 240).then(|| (rect(r.x + 8, r.y + 64, width, width * 300 / 480), 0));
        }
        let cell = ((r.w - 16) / cols).min((r.h - 140) / rows).min(max);
        (cell
            >= match self.kind {
                Kind::Snake => 8,
                Kind::Sudoku => 30,
                Kind::Prism => 30,
                Kind::Tiles => 52,
                _ => 16,
            })
        .then(|| (rect(r.x + 8, r.y + 64, cell * cols, cell * rows), cell))
    }
    pub fn pointer(&mut self, r: Rect, x: i32, y: i32, pressed: u64, now: u64) -> bool {
        if let Some(key) = toolbar_key(r, x, y, pressed) {
            return self.key(key, now);
        }
        let Some((board, cell)) = self.layout(r) else {
            return false;
        };
        if let Game::Breakout(b) = &mut self.game {
            if !self.paused && board.contains(x, y) {
                b.move_paddle((x - board.x) * 480 / board.w - breakout::PADDLE_WIDTH / 2);
                if pressed & 1 != 0 {
                    b.launch();
                    self.last_tick = now;
                }
                return true;
            }
            return false;
        }
        if pressed & 1 == 0 {
            return false;
        }
        if self.kind == Kind::Defense {
            if rect(board.x, board.y + board.h + 8, 140, 24).contains(x, y) {
                return self.key(GameKey::Drop, now);
            }
            if let Some(index) = defense::hit(board, cell, x, y) {
                self.cursor = index;
                return self.key(GameKey::Reveal, now);
            }
            return false;
        }
        let controls = board.y + board.h + 8;
        if self.kind == Kind::Prism && y >= controls {
            return false;
        }
        if y >= controls && y < controls + 24 && x >= board.x && x < board.x + board.w {
            let key = match self.kind {
                Kind::Sudoku => {
                    let button = (x - board.x) / (board.w / 11).min(26);
                    match button {
                        0..=8 => GameKey::Digit(button as u8 + 1),
                        9 => GameKey::Erase,
                        _ => GameKey::Notes,
                    }
                }
                Kind::Sokoban => {
                    if x < board.x + 70 {
                        GameKey::Undo
                    } else {
                        GameKey::Next
                    }
                }
                _ => match (x - board.x) / 70 {
                    0 => GameKey::Left,
                    1 => GameKey::Up,
                    2 => GameKey::Down,
                    _ => GameKey::Right,
                },
            };
            return self.key(key, now);
        }
        if self.paused || self.finished() || !board.contains(x, y) {
            return false;
        }
        match self.kind {
            Kind::Connect4 => {
                self.cursor = ((x - board.x) / cell) as usize;
                self.key(GameKey::Reveal, now)
            }
            Kind::Sudoku => {
                self.cursor = ((y - board.y) / cell * 9 + (x - board.x) / cell) as usize;
                true
            }
            Kind::Prism => {
                self.cursor = ((y - board.y) / cell * 8 + (x - board.x) / cell) as usize;
                self.key(GameKey::Reveal, now)
            }
            _ => false,
        }
    }
    pub fn status(&self) -> &'static str {
        if self.paused {
            return "PAUSED";
        }
        match &self.game {
            Game::Snake(b) => match b.state {
                State::Playing => "SNAKE",
                State::Won => "YOU WIN",
                State::Lost => "GAME OVER",
            },
            Game::Sokoban(b) => {
                if b.won {
                    "LEVEL CLEAR"
                } else {
                    "SOKOBAN"
                }
            }
            Game::Breakout(b) => {
                if b.won {
                    "YOU WIN"
                } else if b.lost {
                    "GAME OVER"
                } else if b.serving {
                    "CLICK / SPACE"
                } else {
                    "BREAKOUT"
                }
            }
            Game::Tiles(b) => {
                if b.won() {
                    "2048 - YOU WIN"
                } else if b.lost() {
                    "NO MOVES"
                } else {
                    "2048"
                }
            }
            Game::Connect4(b) => match b.state {
                ConnectState::Playing => {
                    if b.player == 1 {
                        "PLAYER 1"
                    } else {
                        "PLAYER 2"
                    }
                }
                ConnectState::Won(1) => "PLAYER 1 WINS",
                ConnectState::Won(_) => "PLAYER 2 WINS",
                ConnectState::Draw => "DRAW",
            },
            Game::Sudoku(b) => {
                if b.complete() {
                    "SOLVED"
                } else if self.notes_mode {
                    "NOTES"
                } else {
                    "SUDOKU"
                }
            }
            Game::Prism(b) => match b.state {
                match3::State::Won => "GROVE RESTORED",
                match3::State::Lost => "OUT OF MOVES",
                match3::State::Playing => "PRISM GROVE",
            },
            Game::Defense(b) => match b.state {
                defense::State::Ready => "BUILD YOUR DEFENSE",
                defense::State::Playing => "RAMPART VALE",
                defense::State::Won => "CITY SAVED",
                defense::State::Lost => "CITY FALLEN",
            },
        }
    }
    pub fn draw(&self, p: &mut impl Painter, r: Rect) {
        toolbar(p, r, self.status());
        let Some((board, cell)) = self.layout(r) else {
            p.text(r.x + 8, r.y + 40, "Enlarge window to play", INK, 12);
            return;
        };
        let label_y = r.y + 40;
        match &self.game {
            Game::Defense(b) => {
                b.draw(p, r, board, cell, self.cursor, self.paused, self.notice);
                return;
            }
            Game::Prism(b) => {
                p.text(r.x + 8, label_y, "Score", INK, 12);
                number(p, r.x + 52, label_y, b.score);
                p.text(r.x + 120, label_y, "Goal", INK, 12);
                number(p, r.x + 160, label_y, match3::TARGET);
                p.text(r.x + 224, label_y, "Moves", INK, 12);
                number(p, r.x + 272, label_y, u64::from(b.moves));
                for i in 0..match3::CELLS {
                    let tile = rect(
                        board.x + (i % 8) as i32 * cell,
                        board.y + (i / 8) as i32 * cell,
                        cell - 2,
                        cell - 2,
                    );
                    let selected = self.swap_from == Some(i);
                    p.fill(
                        tile,
                        if selected {
                            0xf9b75e
                        } else if self.cursor == i {
                            ACCENT
                        } else {
                            0x293447
                        },
                    );
                    if self.paused || b.cells[i] == 0 {
                        continue;
                    }
                    let gem = rect(tile.x + 6, tile.y + 6, tile.w - 12, tile.h - 12);
                    let color = PRISM_COLORS[usize::from(b.cells[i] - 1)];
                    let color = if b.phase == match3::Phase::Clearing && b.matched & (1 << i) != 0 {
                        INK
                    } else {
                        color
                    };
                    draw_gem(p, gem, b.cells[i], color);
                }
                p.text(
                    board.x,
                    board.y + board.h + 8,
                    "Click two neighbours / Arrows + Enter",
                    ACCENT,
                    12,
                );
                p.text(
                    board.x,
                    board.y + board.h + 28,
                    if !self.notice.is_empty() {
                        self.notice
                    } else if b.reshuffled {
                        "New grove - no available swaps"
                    } else {
                        "Match 3+ / cascades multiply points"
                    },
                    INK,
                    12,
                );
                p.text(
                    board.x,
                    board.y + board.h + 50,
                    "X: cancel   P: pause   R: restart",
                    ACCENT,
                    12,
                );
                return;
            }
            Game::Snake(b) => {
                p.text(r.x + 8, label_y, "Score", INK, 12);
                number(p, r.x + 60, label_y, (b.len - 3) as u64);
                for i in 0..shared::CELLS {
                    let tile = rect(
                        board.x + (i % 24) as i32 * cell,
                        board.y + (i / 24) as i32 * cell,
                        cell - 1,
                        cell - 1,
                    );
                    let color = if b.body[0] == i {
                        INK
                    } else if b.body[..b.len].contains(&i) {
                        ACCENT
                    } else if b.food == Some(i) {
                        0xf77777
                    } else {
                        0x293447
                    };
                    p.fill(tile, if self.paused { 0x293447 } else { color });
                }
            }
            Game::Sokoban(b) => {
                p.text(r.x + 8, label_y, "Level", INK, 12);
                number(p, r.x + 50, label_y, b.level as u64 + 1);
                p.text(r.x + 88, label_y, "Moves", INK, 12);
                number(p, r.x + 136, label_y, b.moves);
                for i in 0..sokoban::CELLS {
                    let x = board.x + (i % sokoban::WIDTH) as i32 * cell;
                    let y = board.y + (i / sokoban::WIDTH) as i32 * cell;
                    p.fill(
                        rect(x, y, cell - 1, cell - 1),
                        if b.walls[i] { 0x536079 } else { 0x293447 },
                    );
                    if self.paused {
                        continue;
                    }
                    if b.goals[i] {
                        p.fill(rect(x + cell / 3, y + cell / 3, cell / 3, cell / 3), ACCENT);
                    }
                    if b.crates[i] {
                        p.fill(
                            rect(x + 3, y + 3, cell - 7, cell - 7),
                            if b.goals[i] { ACCENT } else { 0xf9b75e },
                        );
                        p.fill(rect(x + 5, y + cell / 2, cell - 11, 2), BACK);
                    }
                    if b.player == i {
                        p.fill(rect(x + cell / 4, y + cell / 4, cell / 2, cell / 2), INK);
                    }
                }
            }
            Game::Breakout(b) => {
                p.text(r.x + 8, label_y, "Score", INK, 12);
                number(p, r.x + 60, label_y, b.score);
                p.text(r.x + 116, label_y, "Lives", INK, 12);
                number(p, r.x + 164, label_y, b.lives as u64);
                p.fill(board, 0x293447);
                let map = |x: i32, y: i32, w: i32, h: i32| {
                    rect(
                        board.x + x * board.w / 480,
                        board.y + y * board.h / 300,
                        (w * board.w / 480).max(1),
                        (h * board.h / 300).max(1),
                    )
                };
                if !self.paused {
                    for i in 0..breakout::BRICKS {
                        if b.bricks[i] {
                            p.fill(
                                map((i % 10) as i32 * 46 + 12, (i / 10) as i32 * 20 + 24, 42, 16),
                                [0xf77777, 0xf9b75e, ACCENT, 0x8fa9ff][i / 10],
                            );
                        }
                    }
                    p.fill(map(b.paddle, 284, 72, 8), INK);
                    let (x, y) = b.ball();
                    p.fill(map(x - 4, y - 4, 8, 8), 0xffffff);
                }
            }
            Game::Tiles(b) => {
                p.text(r.x + 8, label_y, "Score", INK, 12);
                number(p, r.x + 60, label_y, b.score);
                for i in 0..16 {
                    let x = board.x + (i % 4) as i32 * cell;
                    let y = board.y + (i / 4) as i32 * cell;
                    let value = b.cells[i];
                    p.fill(
                        rect(x, y, cell - 3, cell - 3),
                        if value == 0 || self.paused {
                            0x293447
                        } else {
                            [0x536079, 0x407c82, 0x865a32, 0x724769]
                                [value.trailing_zeros() as usize % 4]
                        },
                    );
                    if value != 0 && !self.paused {
                        number_size(p, x + 8, y + cell / 2 - 10, value as u64, 16);
                    }
                }
            }
            Game::Connect4(b) => {
                p.text(r.x + 8, label_y, self.notice, 0xf9b75e, 12);
                p.fill(
                    rect(
                        board.x + self.cursor as i32 * cell,
                        board.y - 4,
                        cell - 2,
                        3,
                    ),
                    ACCENT,
                );
                for i in 0..shared::CONNECT_CELLS {
                    let x = board.x + (i % 7) as i32 * cell;
                    let y = board.y + (i / 7) as i32 * cell;
                    p.fill(rect(x, y, cell - 2, cell - 2), 0x354879);
                    let color = if self.paused {
                        BACK
                    } else {
                        match b.board[i] {
                            1 => 0xf77777,
                            2 => 0xf9b75e,
                            _ => BACK,
                        }
                    };
                    disc(p, x + cell / 2 - 1, y + cell / 2 - 1, cell / 3, color);
                }
            }
            Game::Sudoku(b) => {
                p.text(r.x + 8, label_y, "Red: conflict   N: notes", INK, 12);
                for i in 0..81 {
                    let x = board.x + (i % 9) as i32 * cell;
                    let y = board.y + (i / 9) as i32 * cell;
                    p.fill(
                        rect(x, y, cell - 1, cell - 1),
                        if i == self.cursor {
                            0x407c82
                        } else if sudoku::PUZZLE[i] != b'0' {
                            0x35405a
                        } else {
                            0x293447
                        },
                    );
                    if self.paused {
                        continue;
                    }
                    if b.cells[i] != 0 {
                        let color = if b.conflict(i) {
                            0xf77777
                        } else if sudoku::PUZZLE[i] != b'0' {
                            INK
                        } else {
                            ACCENT
                        };
                        let digit = [b'0' + b.cells[i]];
                        if let Ok(text) = core::str::from_utf8(&digit) {
                            p.text(x + cell / 3, y + cell / 4, text, color, 12);
                        }
                    } else {
                        for d in 1..=9 {
                            if self.notes[i] & (1 << d) != 0 {
                                number_size(
                                    p,
                                    x + ((d - 1) % 3) * cell / 3,
                                    y + ((d - 1) / 3) * cell / 3,
                                    d as u64,
                                    8,
                                );
                            }
                        }
                    }
                }
                for n in [3, 6] {
                    p.fill(rect(board.x + n * cell - 1, board.y, 2, board.h), INK);
                    p.fill(rect(board.x, board.y + n * cell - 1, board.w, 2), INK);
                }
            }
        }
        let controls = board.y + board.h + 8;
        if self.kind == Kind::Sudoku {
            let width = (board.w / 11).min(26);
            for (i, text) in ["1", "2", "3", "4", "5", "6", "7", "8", "9", "X", "N"]
                .iter()
                .enumerate()
            {
                let x = board.x + i as i32 * width;
                p.fill(rect(x, controls, width - 2, 22), 0x35405a);
                p.text(x + 3, controls + 2, text, ACCENT, 12);
            }
        } else if self.kind == Kind::Sokoban {
            p.text(board.x, controls, "Undo", ACCENT, 12);
            p.text(board.x + 70, controls, "Next level", ACCENT, 12);
        } else {
            p.text(
                board.x,
                controls,
                if self.kind == Kind::Breakout {
                    "Mouse / Left Right   Click / Space: serve"
                } else {
                    "Left      Up        Down      Right"
                },
                ACCENT,
                12,
            );
        }
        p.text(
            board.x,
            controls + 26,
            match self.kind {
                Kind::Snake => "Space: start  Arrows: steer  P: pause  R: reset",
                Kind::Sokoban => "Arrows: move  U: undo (128)  N: next  R: reset",
                Kind::Sudoku => "Click / Arrows: select  Digits / X / N  R: reset",
                Kind::Connect4 => "Click column / Arrows + Space  Two local players",
                _ => "Arrows / mouse  P: pause  R: reset",
            },
            INK,
            12,
        );
    }
}

fn disc(p: &mut impl Painter, x: i32, y: i32, r: i32, color: u32) {
    for dy in -r..=r {
        let mut dx = r;
        while dx * dx + dy * dy > r * r {
            dx -= 1;
        }
        p.fill(rect(x - dx, y + dy, dx * 2 + 1, 1), color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn snake_and_breakout_start_pause_restart_timing() {
        let mut a = Arcade::new(Kind::Snake, 0);
        assert!(!a.tick(10000));
        a.key(GameKey::Drop, 10000);
        let head = match &a.game {
            Game::Snake(b) => b.body[0],
            _ => unreachable!(),
        };
        assert!(!a.tick(10179));
        assert!(a.tick(10180));
        assert!(matches!(&a.game,Game::Snake(b) if b.body[0]==head+1));
        a.key(GameKey::Pause, 10180);
        assert!(!a.tick(20000));
        a.key(GameKey::Pause, 20000);
        assert!(!a.tick(20001));
        a.restart(30000);
        assert!(a.paused);
        let mut a = Arcade::new(Kind::Breakout, 0);
        a.key(GameKey::Drop, 0);
        assert!(a.tick(16));
        a.key(GameKey::Pause, 16);
        let before = match &a.game {
            Game::Breakout(b) => b.ball(),
            _ => unreachable!(),
        };
        assert!(!a.tick(10000));
        assert!(matches!(&a.game,Game::Breakout(b) if b.ball()==before));
    }
    #[test]
    fn sudoku_notes_givens_conflict_clear_and_solve() {
        let mut a = Arcade::new(Kind::Sudoku, 0);
        assert!(!a.key(GameKey::Digit(2), 0));
        a.cursor = 2;
        a.key(GameKey::Notes, 0);
        a.key(GameKey::Digit(4), 0);
        assert_eq!(a.notes[2], 1 << 4);
        a.key(GameKey::Notes, 0);
        a.key(GameKey::Digit(5), 0);
        assert!(matches!(&a.game,Game::Sudoku(b) if b.conflict(2)));
        a.key(GameKey::Erase, 0);
        assert_eq!(a.notes[2], 0);
        for i in 0..81 {
            a.cursor = i;
            a.key(GameKey::Digit(sudoku::SOLUTION[i] - b'0'), 0);
        }
        assert!(a.finished());
        assert!(!a.key(GameKey::Erase, 0));
        a.restart(1);
        assert!(!a.finished());
        assert!(!a.notes_mode);
    }
    #[test]
    fn sokoban_undo_win_next_and_mouse_connect() {
        let mut a = Arcade::new(Kind::Sokoban, 0);
        a.key(GameKey::Right, 0);
        a.key(GameKey::Right, 0);
        assert!(a.finished());
        assert!(a.key(GameKey::Undo, 0));
        assert!(!a.finished());
        a.key(GameKey::Right, 0);
        a.key(GameKey::Next, 0);
        assert!(matches!(&a.game,Game::Sokoban(b) if b.level==1));
        let mut a = Arcade::new(Kind::Connect4, 0);
        let r = rect(0, 0, 576, 520);
        let (b, c) = a.layout(r).unwrap();
        for col in [0, 1, 0, 1, 0, 1, 0] {
            assert!(a.pointer(r, b.x + col * c + c / 2, b.y + c / 2, 1, 0));
        }
        assert!(a.finished());
        assert_eq!(a.status(), "PLAYER 1 WINS");
        a.restart(1);
        assert!(!a.finished());
    }
    #[test]
    fn tiles_only_spawn_after_a_move_and_finish() {
        let mut a = Arcade::new(Kind::Tiles, 0);
        if let Game::Tiles(b) = &mut a.game {
            b.cells = [0; 16];
            b.cells[0] = 2;
            b.cells[1] = 2;
        }
        assert!(!a.key(GameKey::Up, 0));
        assert!(a.key(GameKey::Left, 0));
        assert!(
            matches!(&a.game,Game::Tiles(b) if b.score==4&&b.cells.iter().filter(|v|**v!=0).count()==2)
        );
        if let Game::Tiles(b) = &mut a.game {
            b.cells = [0; 16];
            b.cells[0] = 1024;
            b.cells[1] = 1024;
        }
        a.key(GameKey::Left, 0);
        assert!(a.finished());
        assert_eq!(a.status(), "2048 - YOU WIN");
    }
    #[test]
    fn prism_mouse_swaps_animation_pause_and_restart() {
        let mut a = Arcade::new(Kind::Prism, 0);
        if let Game::Prism(b) = &mut a.game {
            b.cells = core::array::from_fn(|i| ((i % 8 + 2 * (i / 8)) % 6 + 1) as u8);
            b.cells[0] = 1;
            b.cells[1] = 2;
            b.cells[2] = 1;
            b.cells[9] = 1;
        }
        let r = rect(0, 0, 576, 520);
        let (board, cell) = a.layout(r).unwrap();
        assert!(a.pointer(r, board.x + cell + cell / 2, board.y + cell / 2, 1, 0));
        assert_eq!(a.swap_from, Some(1));
        assert!(a.pointer(
            r,
            board.x + cell + cell / 2,
            board.y + cell + cell / 2,
            1,
            0
        ));
        assert_eq!(a.swap_from, None);
        assert!(!a.tick(149));
        assert!(a.tick(150));
        assert!(matches!(&a.game, Game::Prism(b) if b.score == 30 && b.moves == 19));
        a.key(GameKey::Pause, 150);
        assert!(!a.tick(9000));
        a.key(GameKey::Pause, 9000);
        assert!(!a.tick(9001));
        assert!(a.tick(9150));
        a.restart(10000);
        assert!(!a.finished());
        assert!(
            matches!(&a.game, Game::Prism(b) if b.score == 0 && b.moves == 20 && b.phase == match3::Phase::Idle)
        );
    }
    #[test]
    fn saved_games_retain_models_notes_selection_rng_and_pause() {
        let mut cache = SavedGames::default();
        for kind in Kind::ALL {
            let mut game = Arcade::new(kind, 42);
            game.paused = true;
            game.cursor = 2;
            game.notes[2] = 16;
            game.notes_mode = true;
            game.swap_from = Some(2);
            if let Game::Tiles(board) = &mut game.game {
                board.score = 24;
            }
            cache.park(game);
        }
        let mut expected = Arcade::new(Kind::Tiles, 42);
        let expected_random = expected.random.below(10000);
        for kind in Kind::ALL {
            let (mut game, retained) = cache.restore(kind, 9000);
            assert!(retained);
            assert!(game.paused);
            assert_eq!(game.cursor, 2);
            assert!(!game.tick(9001));
            if let Game::Tiles(board) = &game.game {
                assert_eq!(board.score, 24);
            }
            if kind == Kind::Tiles {
                assert_eq!(game.random.below(10000), expected_random);
            }
            if kind == Kind::Sudoku {
                assert_eq!(game.notes[2], 16);
                assert!(game.notes_mode);
            }
            if kind == Kind::Prism {
                assert_eq!(game.swap_from, Some(2));
            }
        }
        let (_, retained) = cache.restore(Kind::Tiles, 9100);
        assert!(!retained);
    }
    #[test]
    fn defense_mouse_keyboard_pause_and_clean_restart() {
        let mut a = Arcade::new(Kind::Defense, 0);
        let r = rect(0, 0, 576, 520);
        let (map, cell) = a.layout(r).unwrap();
        let (x, y) = defense::screen(map, cell, 3 * 256 + 128, 2 * 256 + 128);
        assert!(a.pointer(r, x, y, 1, 0));
        assert_eq!(a.cursor, 23);
        assert_eq!(a.notice, "Archer placed");
        a.key(GameKey::Right, 0);
        a.key(GameKey::Reveal, 0);
        assert!(
            matches!(&a.game, Game::Defense(b) if b.gold == 30 && b.towers.iter().flatten().count() == 2)
        );
        assert!(a.key(GameKey::Drop, 0));
        assert!(a.tick(100));
        a.key(GameKey::Pause, 100);
        assert!(!a.tick(9000));
        assert!(matches!(&a.game, Game::Defense(b) if b.enemies[0].progress == 32));
        a.key(GameKey::Pause, 9000);
        assert!(!a.tick(9001));
        assert!(a.tick(9100));
        a.restart(10000);
        assert_eq!(a.status(), "BUILD YOUR DEFENSE");
        assert!(
            matches!(&a.game, Game::Defense(b) if b.gold == 90 && b.health == 100 &&
            b.towers.iter().all(Option::is_none) && b.arrows.iter().all(|arrow| !arrow.active))
        );
    }
}
