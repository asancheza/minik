#![no_std]
#![no_main]
use core::fmt::{self, Write};
use minik_user::{
    self as os,
    buffer::Buffer,
    games::{Mines, Random, State, MINE_CELLS, MINE_COUNT, MINE_WIDTH},
    gameterminal::{direction, line, state_text},
    terminal::{Key, Keys},
};
os::entry!(main);

fn render(game: &Mines, cursor: usize) -> os::Result<()> {
    let mut frame = Buffer::<4096>::default();
    let build = |frame: &mut Buffer<4096>| -> fmt::Result {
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
    build(&mut frame).map_err(|_| os::TOO_LARGE)?;
    os::write(frame.bytes())?;
    Ok(())
}

fn run() -> os::Result<()> {
    let mut random = Random::new(os::monotonic_ms()?);
    let mut game = Mines::default();
    let mut cursor = 0;
    let mut keys = Keys::default();
    render(&game, cursor)?;
    loop {
        let mut dirty = false;
        for _ in 0..32 {
            let Some(byte) = os::poll_key()? else { break };
            let Some(key) = keys.decode_key(byte) else {
                continue;
            };
            match key {
                Key::Byte(b'q' | 3) => return Ok(()),
                Key::Byte(b'r') => {
                    game = Mines::default();
                    cursor = 0;
                }
                Key::Byte(b'f') => game.flag(cursor),
                Key::Byte(b'\r' | b'\n' | b' ') => game.reveal(cursor, &mut random),
                _ => {
                    if let Some(dir) = direction(key) {
                        if let Some(cell) = dir.move_cell(cursor, MINE_WIDTH, MINE_WIDTH) {
                            cursor = cell;
                        }
                    }
                }
            }
            dirty = true;
        }
        if dirty {
            render(&game, cursor)?;
        }
        os::thread::sleep_ms(10)?;
    }
}

fn main() -> i32 {
    os::gameterminal::main("mines", run)
}
