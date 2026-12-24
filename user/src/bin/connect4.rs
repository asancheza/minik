#![no_std]
#![no_main]
use core::fmt::{self, Write};
use minik_user::{
    self as os,
    buffer::Buffer,
    games::{Connect4, ConnectState, Direction, MoveError, CONNECT_HEIGHT, CONNECT_WIDTH},
    gameterminal::{direction, line},
    terminal::{Key, Keys},
};
os::entry!(main);

fn render(game: &Connect4, selected: usize, status: &str) -> os::Result<()> {
    let mut frame = Buffer::<4096>::default();
    let build = |frame: &mut Buffer<4096>| -> fmt::Result {
        frame.write_str("\x1b[H")?;
        line(
            frame,
            format_args!("MINIK CONNECT4 | Two local players: 1 = X, 2 = O"),
        )?;
        match game.state {
            ConnectState::Playing => line(
                frame,
                format_args!("Player {} to move | Moves: {}", game.player, game.moves),
            )?,
            ConnectState::Won(player) => line(
                frame,
                format_args!(
                    "Player {} wins! | Moves: {} | r to restart",
                    player, game.moves
                ),
            )?,
            ConnectState::Draw => line(
                frame,
                format_args!("Draw! | Moves: {} | r to restart", game.moves),
            )?,
        }
        line(
            frame,
            format_args!("Left/Right or A/D: column | Enter/Space: drop | r: restart"),
        )?;
        line(
            frame,
            format_args!("q/Ctrl-C: quit | Column: {}", selected + 1),
        )?;
        frame.write_char(' ')?;
        for column in 0..CONNECT_WIDTH {
            write!(frame, " {} ", if column == selected { '^' } else { ' ' })?;
        }
        line(frame, format_args!(""))?;
        line(frame, format_args!("+---------------------+"))?;
        for row in 0..CONNECT_HEIGHT {
            frame.write_char('|')?;
            for column in 0..CONNECT_WIDTH {
                frame.write_char(' ')?;
                frame.write_char(match game.board[row * CONNECT_WIDTH + column] {
                    1 => 'X',
                    2 => 'O',
                    _ => '.',
                })?;
                frame.write_char(' ')?;
            }
            line(frame, format_args!("|"))?;
        }
        line(frame, format_args!("+---------------------+"))?;
        line(frame, format_args!("  1  2  3  4  5  6  7"))?;
        line(frame, format_args!("{}", status))?;
        line(
            frame,
            format_args!("Native Connect4 | 7x6 board | 80x24 minimum"),
        )?;
        Ok(())
    };
    build(&mut frame).map_err(|_| os::TOO_LARGE)?;
    os::write(frame.bytes())?;
    Ok(())
}

fn run() -> os::Result<()> {
    let mut game = Connect4::default();
    let mut selected = CONNECT_WIDTH / 2;
    let mut keys = Keys::default();
    let mut status = "";
    render(&game, selected, status)?;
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
                    game = Connect4::default();
                    selected = CONNECT_WIDTH / 2;
                    status = "";
                }
                Key::Byte(b'\r' | b'\n' | b' ') => {
                    status = match game.drop_piece(selected) {
                        Ok(_) => "",
                        Err(MoveError::FullColumn) => "Column full - choose another column",
                        Err(MoveError::Finished) => "Round finished - r to restart",
                        Err(MoveError::InvalidColumn) => return Err(os::INVALID),
                    };
                }
                _ => match direction(key) {
                    Some(Direction::Left) => selected = selected.saturating_sub(1),
                    Some(Direction::Right) => selected = (selected + 1).min(CONNECT_WIDTH - 1),
                    _ => {}
                },
            }
            dirty = true;
        }
        if dirty {
            render(&game, selected, status)?;
        }
        os::thread::sleep_ms(10)?;
    }
}

fn main() -> i32 {
    os::gameterminal::main("connect4", run)
}
