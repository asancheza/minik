#![no_std]
#![no_main]
use core::fmt::{self, Write};
use minik_user::{
    self as os,
    buffer::Buffer,
    games::{
        Direction, Mines, Random, Snake, State, HEIGHT, MINE_CELLS, MINE_COUNT, MINE_WIDTH, WIDTH,
    },
    terminal::{Key, Keys, Screen},
};
os::entry!(main);

const TICK_MS: u64 = 180;

fn direction(key: Key) -> Option<Direction> {
    match key {
        Key::Up | Key::Byte(b'w' | b'W') => Some(Direction::Up),
        Key::Down | Key::Byte(b's' | b'S') => Some(Direction::Down),
        Key::Left | Key::Byte(b'a' | b'A') => Some(Direction::Left),
        Key::Right | Key::Byte(b'd' | b'D') => Some(Direction::Right),
        _ => None,
    }
}

fn line(frame: &mut Buffer<4096>, args: fmt::Arguments<'_>) -> fmt::Result {
    frame.write_fmt(args)?;
    frame.write_str("\x1b[K\r\n")
}

fn state_text(state: State) -> &'static str {
    match state {
        State::Playing => "Playing",
        State::Lost => "Lost - r to restart",
        State::Won => "Won - r to restart",
    }
}

fn snake_frame(game: &Snake, paused: bool) -> os::Result<()> {
    let mut frame = Buffer::<4096>::default();
    let render = |frame: &mut Buffer<4096>| -> fmt::Result {
        frame.write_str("\x1b[H")?;
        line(
            frame,
            format_args!(
                "MINIK SNAKE | Score: {} | {}",
                game.len - 3,
                if paused {
                    "Paused"
                } else {
                    state_text(game.state)
                }
            ),
        )?;
        line(
            frame,
            format_args!("Arrows/WASD: turn | p/Space: pause | r: restart | q/Ctrl-C: quit"),
        )?;
        line(frame, format_args!("+------------------------+"))?;
        for y in 0..HEIGHT {
            frame.write_char('|')?;
            for x in 0..WIDTH {
                let cell = y * WIDTH + x;
                frame.write_char(if game.body[0] == cell {
                    '@'
                } else if game.body[1..game.len].contains(&cell) {
                    'o'
                } else if game.food == Some(cell) {
                    '*'
                } else {
                    ' '
                })?;
            }
            line(frame, format_args!("|"))?;
        }
        line(frame, format_args!("+------------------------+"))?;
        line(
            frame,
            format_args!("180 ms per step | walls are fatal | 80x24 minimum"),
        )?;
        Ok(())
    };
    render(&mut frame).map_err(|_| os::TOO_LARGE)?;
    os::write(frame.bytes())?;
    Ok(())
}

fn mines_frame(game: &Mines, cursor: usize) -> os::Result<()> {
    let mut frame = Buffer::<4096>::default();
    let render = |frame: &mut Buffer<4096>| -> fmt::Result {
        frame.write_str("\x1b[H")?;
        line(
            frame,
            format_args!(
                "MINIK MINESWEEPER | {} | Safe: {}/{} | Flags: {}/{}",
                state_text(game.state),
                game.safe_revealed,
                MINE_CELLS - MINE_COUNT,
                game.flags.iter().filter(|&&flag| flag).count(),
                MINE_COUNT
            ),
        )?;
        line(
            frame,
            format_args!("Arrows/WASD: move | Enter/Space: reveal | f: flag | r: restart"),
        )?;
        line(
            frame,
            format_args!("q/Ctrl-C: quit | first reveal is safe | 80x24 minimum"),
        )?;
        line(frame, format_args!("+---------------------------+"))?;
        for y in 0..MINE_WIDTH {
            frame.write_char('|')?;
            for x in 0..MINE_WIDTH {
                let cell = y * MINE_WIDTH + x;
                let symbol = if game.state != State::Playing && game.mines[cell] {
                    '*'
                } else if game.flags[cell] {
                    'F'
                } else if !game.revealed[cell] {
                    '#'
                } else if game.adjacent[cell] == 0 {
                    '.'
                } else {
                    char::from(b'0' + game.adjacent[cell])
                };
                if cursor == cell {
                    write!(frame, "\x1b[7m[{symbol}]\x1b[0m")?;
                } else {
                    write!(frame, " {symbol} ")?;
                }
            }
            line(frame, format_args!("|"))?;
        }
        line(frame, format_args!("+---------------------------+"))?;
        line(
            frame,
            format_args!(
                "Cursor: {},{}",
                cursor % MINE_WIDTH + 1,
                cursor / MINE_WIDTH + 1
            ),
        )?;
        line(
            frame,
            format_args!("Native Minesweeper | 9x9 board, 10 mines"),
        )?;
        Ok(())
    };
    render(&mut frame).map_err(|_| os::TOO_LARGE)?;
    os::write(frame.bytes())?;
    Ok(())
}

fn run(snake: bool) -> os::Result<i32> {
    if !os::is_console(0)? || !os::is_console(1)? {
        os::write_all(2, b"games: interactive console input and output required\n")?;
        return Ok(1);
    }
    let mut random = Random::new(os::monotonic_ms()?);
    let mut snake_game = Snake::new(&mut random);
    let mut mines = Mines::default();
    let mut cursor = 0;
    let mut paused = false;
    let mut next = os::monotonic_ms()? + TICK_MS;
    let mut keys = Keys::default();
    let _screen = Screen::enter();
    let mut dirty = true;
    loop {
        // Bound each input batch so a full serial queue cannot starve the timer.
        for _ in 0..32 {
            let Some(byte) = os::poll_key()? else { break };
            let Some(key) = keys.decode_key(byte) else {
                continue;
            };
            if matches!(key, Key::Byte(b'q' | 3)) {
                return Ok(0);
            }
            if key == Key::Byte(b'r') {
                snake_game = Snake::new(&mut random);
                mines = Mines::default();
                cursor = 0;
                paused = false;
                next = os::monotonic_ms()? + TICK_MS;
            } else if snake {
                if let Some(dir) = direction(key) {
                    if !paused {
                        snake_game.turn(dir);
                    }
                } else if matches!(key, Key::Byte(b'p' | b' '))
                    && snake_game.state == State::Playing
                {
                    paused = !paused;
                    next = os::monotonic_ms()? + TICK_MS;
                }
            } else if let Some(dir) = direction(key) {
                if let Some(cell) = dir.move_cell(cursor, MINE_WIDTH, MINE_WIDTH) {
                    cursor = cell;
                }
            } else {
                match key {
                    Key::Byte(b'f') => mines.flag(cursor),
                    Key::Byte(b'\r' | b'\n' | b' ') => mines.reveal(cursor, &mut random),
                    _ => {}
                }
            }
            dirty = true;
        }
        let now = os::monotonic_ms()?;
        if snake && !paused && snake_game.state == State::Playing && now >= next {
            snake_game.tick(&mut random);
            next = now + TICK_MS;
            dirty = true;
        }
        if dirty {
            if snake {
                snake_frame(&snake_game, paused)?;
            } else {
                mines_frame(&mines, cursor)?;
            }
            dirty = false;
        }
        os::thread::sleep_ms(10)?;
    }
}

fn main() -> i32 {
    let mut buffer = [0; os::MAX_ARGS];
    let args = os::require(os::args(&mut buffer), "games: args");
    let mut parts = args.split_whitespace().skip(1);
    let mode = parts.next();
    if parts.next().is_some() || !matches!(mode, Some("snake" | "mines")) {
        os::println!("usage: games snake | games mines");
        return if mode.is_none() || mode == Some("--help") {
            0
        } else {
            2
        };
    }
    match run(mode == Some("snake")) {
        Ok(status) => status,
        Err(error) => {
            os::eprintln!("games: {}", os::error_message(error));
            1
        }
    }
}
