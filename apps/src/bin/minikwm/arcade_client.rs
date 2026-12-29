use super::{GameKey, MinesWidget, Painter, Rect, TetrisWidget};
use minik_apps::{
    arcade::{Arcade, Game, Kind, SavedGames},
    arcade_menu::{Action, Choice, LowerMenu},
};
use minik_user as os;

const STORE_PAGES: usize = core::mem::size_of::<SavedGames>().div_ceil(os::PAGE_SIZE);
struct Store(core::ptr::NonNull<SavedGames>);
impl Store {
    // Keep retained models out of Content's bounded initialization stack.
    #[inline(never)]
    fn new() -> os::Result<Self> {
        let address = os::memory::reserve(STORE_PAGES, os::VM_READ | os::VM_WRITE)?;
        let pointer = core::ptr::NonNull::new(address as *mut SavedGames).ok_or(os::NO_MEMORY)?;
        unsafe {
            pointer.as_ptr().write(SavedGames::default());
        }
        Ok(Self(pointer))
    }
}
impl core::ops::Deref for Store {
    type Target = SavedGames;
    fn deref(&self) -> &SavedGames {
        unsafe { self.0.as_ref() }
    }
}
impl core::ops::DerefMut for Store {
    fn deref_mut(&mut self) -> &mut SavedGames {
        unsafe { self.0.as_mut() }
    }
}
impl Drop for Store {
    fn drop(&mut self) {
        unsafe {
            core::ptr::drop_in_place(self.0.as_ptr());
        }
        if let Err(error) = os::memory::unmap(self.0.as_ptr() as u64, STORE_PAGES) {
            os::eprintln!("arcade store unmap: {} ({error})", os::error_message(error));
        }
    }
}

pub struct Games {
    game: Option<Arcade>,
    saved: Store,
    choice: Option<Choice>,
    menu: LowerMenu,
}
impl Games {
    pub fn needs_tick(&self) -> bool {
        !self.menu.open && self.game.as_ref().is_some_and(|game| !game.paused)
    }
    pub fn new(kind: Option<Kind>, now: u64) -> os::Result<Self> {
        let choice = kind.map(Choice::Native);
        Ok(Self {
            game: kind.map(|kind| Arcade::new(kind, now)),
            saved: Store::new()?,
            choice,
            menu: LowerMenu::new(kind.is_none(), choice.map_or(0, Choice::index)),
        })
    }
    fn choose(
        &mut self,
        choice: Choice,
        now: u64,
        mines: &mut Option<MinesWidget>,
        tetris: &mut Option<TetrisWidget>,
    ) {
        self.suspend(now);
        let mut retained = self.choice == Some(choice);
        if !retained {
            if let Some(game) = self.game.take() {
                self.saved.park(game);
            }
            match choice {
                Choice::Native(kind) => {
                    let (game, existed) = self.saved.restore(kind, now);
                    self.game = Some(game);
                    retained = existed;
                }
                Choice::Mines => {
                    retained = mines.is_some();
                    mines.get_or_insert_with(|| MinesWidget::new(now));
                }
                Choice::Tetris => {
                    retained = tetris.is_some();
                    tetris.get_or_insert_with(|| TetrisWidget::new(now));
                }
            }
        }
        self.choice = Some(choice);
        self.menu.open = false;
        self.menu.selected = choice.index();
        os::println!(
            "arcade: selected kind={} retained={}",
            choice.slug(),
            retained
        );
    }
    fn menu_action(
        &mut self,
        action: Action,
        now: u64,
        mines: &mut Option<MinesWidget>,
        tetris: &mut Option<TetrisWidget>,
    ) -> bool {
        match action {
            Action::None => false,
            Action::Changed => {
                if self.menu.open {
                    self.suspend(now);
                }
                true
            }
            Action::Choose(choice) => {
                self.choose(choice, now, mines, tetris);
                true
            }
        }
    }
    pub fn kind(&self) -> &'static str {
        self.choice.map_or("menu", Choice::slug)
    }
    pub fn is_mines(&self) -> bool {
        !self.menu.open && self.choice == Some(Choice::Mines)
    }
    pub fn is_tetris(&self) -> bool {
        !self.menu.open && self.choice == Some(Choice::Tetris)
    }
    pub fn key(
        &mut self,
        key: GameKey,
        now: u64,
        mines: &mut Option<MinesWidget>,
        tetris: &mut Option<TetrisWidget>,
    ) -> bool {
        if matches!(key, GameKey::Restart) && self.choice.is_some() {
            self.menu.open = false;
        }
        let action = self.menu.key(key);
        if self.menu_action(action, now, mines, tetris) {
            return true;
        }
        if self.menu.open {
            return false;
        }
        match self.choice {
            Some(Choice::Native(kind)) => {
                let key = if kind == Kind::Sokoban && matches!(key, GameKey::Notes) {
                    GameKey::Next
                } else {
                    key
                };
                self.game
                    .as_mut()
                    .expect("selected native game")
                    .key(key, now)
            }
            Some(Choice::Mines) => mines.as_mut().expect("selected mines").key(key, now),
            Some(Choice::Tetris) => tetris.as_mut().expect("selected tetris").key(key, now),
            None => false,
        }
    }
    pub fn pointer(
        &mut self,
        r: Rect,
        x: i32,
        y: i32,
        pressed: u64,
        now: u64,
        mines: &mut Option<MinesWidget>,
        tetris: &mut Option<TetrisWidget>,
    ) -> bool {
        let action = self.menu.pointer(r, x, y, pressed);
        if self.menu_action(action, now, mines, tetris) {
            return true;
        }
        if self.menu.open {
            return false;
        }
        let r = LowerMenu::game_rect(r);
        match self.choice {
            Some(Choice::Native(_)) => self
                .game
                .as_mut()
                .expect("selected game")
                .pointer(r, x, y, pressed, now),
            Some(Choice::Mines) => mines
                .as_mut()
                .expect("selected mines")
                .pointer(r, x, y, pressed, now),
            Some(Choice::Tetris) => tetris
                .as_mut()
                .expect("selected tetris")
                .pointer(r, x, y, pressed, now),
            None => false,
        }
    }
    pub fn suspend(&mut self, now: u64) {
        if let Some(game) = &mut self.game {
            if !game.paused && !game.finished() {
                game.key(GameKey::Pause, now);
            }
        }
    }
    pub fn tick(&mut self, now: u64) -> bool {
        if self.menu.open {
            self.suspend(now);
            return false;
        }
        self.game.as_mut().is_some_and(|game| game.tick(now))
    }
    pub fn draw(
        &self,
        p: &mut impl Painter,
        r: Rect,
        mines: Option<&MinesWidget>,
        tetris: Option<&TetrisWidget>,
    ) {
        let game_rect = LowerMenu::game_rect(r);
        match self.choice {
            Some(Choice::Native(_)) => self
                .game
                .as_ref()
                .expect("selected game")
                .draw(p, game_rect),
            Some(Choice::Mines) => mines.expect("selected mines").draw(p, game_rect),
            Some(Choice::Tetris) => tetris.expect("selected tetris").draw(p, game_rect),
            None => {
                p.fill(game_rect, 0x171d2b);
                for (offset, text, color, size) in [
                    (16, "ARCADE", 0xe8edf8, 24),
                    (52, "Thirteen native games. Choose below.", 0x57d8c3, 12),
                    (76, "Games / G opens the lower menu.", 0xe8edf8, 12),
                    (
                        100,
                        "States retained. P resumes a paused game.",
                        0xe8edf8,
                        12,
                    ),
                ] {
                    if offset + i32::from(size) > game_rect.h {
                        continue;
                    }
                    let count =
                        ((game_rect.w - 24) / minik_apps::ui::text_advance(size)).max(0) as usize;
                    p.text(
                        r.x + 12,
                        r.y + offset,
                        &text[..text.len().min(count)],
                        color,
                        size,
                    );
                }
            }
        }
        self.menu.draw(p, r, self.choice);
    }
    pub fn trace(&self, mines: Option<&MinesWidget>, tetris: Option<&TetrisWidget>) {
        if self.choice == Some(Choice::Mines) {
            let game = mines.expect("selected mines");
            os::println!(
                "arcade kind=mines flags={} revealed={} elapsed={} state={:?} cursor={} paused={}",
                game.game.flags.iter().filter(|v| **v).count(),
                game.game.revealed.iter().filter(|v| **v).count(),
                game.elapsed_ms,
                game.game.state,
                game.cursor,
                game.paused
            );
            return;
        }
        if self.choice == Some(Choice::Tetris) {
            let game = tetris.expect("selected tetris");
            os::println!(
                "arcade kind=tetris filled={} x={} y={} score={} lines={} lost={} paused={}",
                game.game.cells.iter().filter(|v| **v).count(),
                game.game.x,
                game.game.y,
                game.game.score,
                game.game.lines,
                game.game.lost,
                game.paused
            );
            return;
        }
        let Some(game) = &self.game else {
            os::println!("arcade kind=menu");
            return;
        };
        match &game.game {
            Game::Chess(b)=>os::println!("arcade kind=chess turn={} state={:?} mode={:?} paused={}",b.position.turn,b.state,b.mode,game.paused),
            Game::Checkers(b)=>os::println!("arcade kind=checkers turn={} chain={:?} state={:?} mode={:?} paused={}",b.position.turn,b.position.chain,b.state,b.mode,game.paused),
            Game::Solitaire(b)=>os::println!("arcade kind=solitaire moves={} stock={} won={} paused={}",b.moves,b.stock_count(),b.won(),game.paused),
            Game::Snake(b)=>os::println!("arcade kind=snake head={} len={} state={:?} paused={}",b.body[0],b.len,b.state,game.paused),
            Game::Sokoban(b)=>os::println!("arcade kind=sokoban level={} moves={} pushes={} won={} paused={}",b.level,b.moves,b.pushes,b.won,game.paused),
            Game::Breakout(b)=>{let(x,y)=b.ball();os::println!("arcade kind=breakout x={} y={} paddle={} score={} lives={} bricks={} won={} lost={} serving={} paused={}",
                x,y,b.paddle,b.score,b.lives,b.bricks.iter().filter(|v|**v).count(),b.won,b.lost,b.serving,game.paused);},
            Game::Tiles(b)=>os::println!("arcade kind=2048 score={} tiles={} won={} lost={} paused={}",b.score,b.cells.iter().filter(|v|**v!=0).count(),b.won(),b.lost(),game.paused),
            Game::Connect4(b)=>os::println!("arcade kind=connect4 moves={} player={} state={:?} cursor={} paused={}",b.moves,b.player,b.state,game.cursor,game.paused),
            Game::Sudoku(b)=>os::println!("arcade kind=sudoku cursor={} value={} notes={} note-mode={} conflicts={} solved={} paused={}",game.cursor,b.cells[game.cursor],
                game.notes[game.cursor],game.notes_mode,(0..81).filter(|i|b.conflict(*i)).count(),b.complete(),game.paused),
            Game::Prism(b)=>os::println!("arcade kind=prism score={} moves={} phase={:?} cascade={} state={:?} cursor={} from={:?} notice={} paused={}",
                b.score,b.moves,b.phase,b.cascade,b.state,game.cursor,game.swap_from,game.notice,game.paused),
            Game::Defense(b)=>os::println!("arcade kind=defense gold={} city={} wave={} towers={} enemies={} arrows={} shots={} kills={} score={} state={:?} cursor={} notice={} paused={}",
                b.gold,b.health,b.wave,b.towers.iter().flatten().count(),b.enemies.iter().filter(|enemy|enemy.active).count(),
                b.arrows.iter().filter(|arrow|arrow.active).count(),b.shots,b.kills,b.score,b.state,game.cursor,game.notice,game.paused),
        }
    }
}
