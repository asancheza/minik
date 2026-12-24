use super::*;
use crate::{
    game2048::{self, Random},
    sudoku, tetris,
};

fn direction(key: Key) -> Option<game2048::Direction> {
    match key {
        Key::Up | Key::Byte(b'w') => Some(game2048::Direction::Up),
        Key::Down | Key::Byte(b's') => Some(game2048::Direction::Down),
        Key::Left | Key::Byte(b'a') => Some(game2048::Direction::Left),
        Key::Right | Key::Byte(b'd') => Some(game2048::Direction::Right),
        _ => None,
    }
}

pub fn game2048(args: &str) -> Result {
    if !args.is_empty() {
        return Err("usage: 2048".into());
    }
    let _screen = console()?;
    let mut random = Random::new(os::monotonic_ms()?);
    let mut board = game2048::Board::new(&mut random);
    let mut keys = Keys::default();
    loop {
        let mut out = Buffer::<4096>::default();
        out.write_str("\x1b[H")?;
        line(
            &mut out,
            format_args!(
                "MINIK 2048 | Score: {} | {}",
                board.score,
                if board.lost() {
                    "Lost"
                } else if board.won() {
                    "Won - keep playing!"
                } else {
                    "Playing"
                }
            ),
        )?;
        for row in board.cells.chunks(4) {
            line(
                &mut out,
                format_args!("+-----------+-----------+-----------+-----------+"),
            )?;
            for value in row {
                write!(out, "|{value:^11}")?;
            }
            line(&mut out, format_args!("|"))?;
        }
        line(
            &mut out,
            format_args!("+-----------+-----------+-----------+-----------+"),
        )?;
        line(
            &mut out,
            format_args!("Arrows/WASD move | r restart | q/Ctrl-C quit"),
        )?;
        frame(&out)?;
        let key = next_key(&mut keys)?;
        if quit(key) {
            break;
        }
        if key == Key::Byte(b'r') {
            board = game2048::Board::new(&mut random);
        } else if let Some(dir) = direction(key) {
            if board.slide(dir) {
                board.spawn(&mut random);
            }
        }
    }
    Ok(())
}

pub fn sudoku(args: &str) -> Result {
    if !args.is_empty() {
        return Err("usage: sudoku".into());
    }
    let _screen = console()?;
    let mut board = sudoku::Board::default();
    let mut cursor = 0usize;
    let mut keys = Keys::default();
    let mut status = "";
    loop {
        let mut out = Buffer::<4096>::default();
        out.write_str("\x1b[H")?;
        line(
            &mut out,
            format_args!(
                "MINIK SUDOKU | {} | Cursor: {},{}",
                if board.complete() {
                    "Completed!"
                } else {
                    "Playing"
                },
                cursor % 9 + 1,
                cursor / 9 + 1
            ),
        )?;
        for y in 0..9 {
            if y % 3 == 0 {
                line(&mut out, format_args!("+---------+---------+---------+"))?;
            }
            for x in 0..9 {
                if x % 3 == 0 {
                    out.write_char('|')?;
                }
                let i = y * 9 + x;
                let digit = board.cells[i];
                let symbol = if digit == 0 {
                    '.'
                } else {
                    char::from(b'0' + digit)
                };
                let style = if cursor == i {
                    "\x1b[7m"
                } else if board.conflict(i) {
                    "\x1b[31m"
                } else if sudoku::PUZZLE[i] != b'0' {
                    "\x1b[1m"
                } else {
                    ""
                };
                write!(out, "{style} {symbol} \x1b[0m")?;
            }
            line(&mut out, format_args!("|"))?;
        }
        line(&mut out, format_args!("+---------+---------+---------+"))?;
        line(&mut out, format_args!("{status}"))?;
        line(
            &mut out,
            format_args!("Arrows/WASD move | 1-9 enter | 0/Backspace erase | r restart"),
        )?;
        line(
            &mut out,
            format_args!("Bold: given | red: conflict | q/Ctrl-C quit"),
        )?;
        frame(&out)?;
        let key = next_key(&mut keys)?;
        if quit(key) {
            break;
        }
        status = "";
        match key {
            Key::Byte(b'r') => {
                board = sudoku::Board::default();
                cursor = 0;
            }
            Key::Byte(b @ b'1'..=b'9') => {
                if !board.set(cursor, b - b'0') {
                    status = "Given cells are protected";
                } else if board.conflict(cursor) {
                    status = "Conflict in row, column or box";
                }
            }
            Key::Byte(b'0' | 8 | 127) => {
                if !board.set(cursor, 0) {
                    status = "Given cells are protected";
                }
            }
            _ => {
                if let Some(dir) = direction(key) {
                    use game2048::Direction::*;
                    cursor = match dir {
                        Left if cursor % 9 != 0 => cursor - 1,
                        Right if cursor % 9 < 8 => cursor + 1,
                        Up if cursor >= 9 => cursor - 9,
                        Down if cursor < 72 => cursor + 9,
                        _ => cursor,
                    };
                }
            }
        }
    }
    Ok(())
}

fn tetris_frame(board: &tetris::Board, paused: bool) -> Result {
    let mut out = Buffer::<4096>::default();
    out.write_str("\x1b[H")?;
    line(
        &mut out,
        format_args!(
            "MINIK TETRIS | Score: {} | Lines: {} | {}",
            board.score,
            board.lines,
            if board.lost {
                "Game over"
            } else if paused {
                "Paused"
            } else {
                "Playing"
            }
        ),
    )?;
    let blocks = board.blocks(board.x, board.y, board.rotation);
    for y in 0..tetris::HEIGHT {
        out.write_char('|')?;
        for x in 0..tetris::WIDTH {
            let filled = board.cells[y * tetris::WIDTH + x]
                || (!board.lost && blocks.contains(&(x as i8, y as i8)));
            out.write_str(if filled { "[]" } else { "  " })?;
        }
        line(&mut out, format_args!("|"))?;
    }
    line(&mut out, format_args!("+--------------------+"))?;
    line(
        &mut out,
        format_args!("Arrows/A,D move | Up/W rotate | Down/S soft | Space drop"),
    )?;
    line(
        &mut out,
        format_args!("p pause | r restart | q/Ctrl-C quit | 600ms gravity, no wall kicks"),
    )?;
    frame(&out)
}

pub fn tetris(args: &str) -> Result {
    if !args.is_empty() {
        return Err("usage: tetris".into());
    }
    let _screen = console()?;
    let mut random = Random::new(os::monotonic_ms()?);
    let mut board = tetris::Board::new(&mut random);
    let mut keys = Keys::default();
    let mut paused = false;
    let mut deadline = os::monotonic_ms()? + 600;
    tetris_frame(&board, paused)?;
    loop {
        let mut changed = false;
        if let Some(b) = os::poll_key()? {
            if let Some(key) = keys.decode_key(b) {
                if quit(key) {
                    break;
                }
                match key {
                    Key::Byte(b'r') => {
                        board = tetris::Board::new(&mut random);
                        paused = false;
                        deadline = os::monotonic_ms()? + 600;
                    }
                    Key::Byte(b'p') => {
                        paused = !paused;
                        deadline = os::monotonic_ms()? + 600;
                    }
                    _ if !paused && !board.lost => match key {
                        Key::Left | Key::Byte(b'a') => board.move_by(-1),
                        Key::Right | Key::Byte(b'd') => board.move_by(1),
                        Key::Up | Key::Byte(b'w') => board.rotate(),
                        Key::Down | Key::Byte(b's') => {
                            board.step(&mut random);
                            deadline = os::monotonic_ms()? + 600;
                        }
                        Key::Byte(b' ') => {
                            board.drop_piece(&mut random);
                            deadline = os::monotonic_ms()? + 600;
                        }
                        _ => {}
                    },
                    _ => {}
                }
                changed = true;
            }
        }
        let now = os::monotonic_ms()?;
        if !paused && !board.lost && now >= deadline {
            board.step(&mut random);
            deadline = now + 600;
            changed = true;
        }
        if changed {
            tetris_frame(&board, paused)?;
        }
        os::thread::sleep_ms(10)?;
    }
    Ok(())
}
