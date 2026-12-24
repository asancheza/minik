#![no_std]
#![no_main]
use core::fmt::{self, Write};
use minik_user::{
    self as os,
    buffer::Buffer,
    games::{Random, Snake, State, HEIGHT, WIDTH},
    gameterminal::{direction, line, state_text},
    terminal::{Key, Keys},
};
os::entry!(main);

const TICK_MS: u64 = 180;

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

fn run() -> os::Result<()> {
    let mut random = Random::new(os::monotonic_ms()?);
    let mut snake_game = Snake::new(&mut random);
    let mut paused = false;
    let mut next = os::monotonic_ms()? + TICK_MS;
    let mut keys = Keys::default();
    let mut dirty = true;
    loop {
        // Bound each input batch so a full serial queue cannot starve the timer.
        for _ in 0..32 {
            let Some(byte) = os::poll_key()? else { break };
            let Some(key) = keys.decode_key(byte) else {
                continue;
            };
            if matches!(key, Key::Byte(b'q' | 3)) {
                return Ok(());
            }
            if key == Key::Byte(b'r') {
                snake_game = Snake::new(&mut random);
                paused = false;
                next = os::monotonic_ms()? + TICK_MS;
            } else if let Some(dir) = direction(key) {
                if !paused {
                    snake_game.turn(dir);
                }
            } else if matches!(key, Key::Byte(b'p' | b' ')) && snake_game.state == State::Playing {
                paused = !paused;
                next = os::monotonic_ms()? + TICK_MS;
            }
            dirty = true;
        }
        let now = os::monotonic_ms()?;
        if !paused && snake_game.state == State::Playing && now >= next {
            snake_game.tick(&mut random);
            next = now + TICK_MS;
            dirty = true;
        }
        if dirty {
            snake_frame(&snake_game, paused)?;
            dirty = false;
        }
        os::thread::sleep_ms(10)?;
    }
}

fn main() -> i32 {
    os::gameterminal::main("snake", run)
}
