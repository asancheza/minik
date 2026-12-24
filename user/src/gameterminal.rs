use crate::{
    self as os,
    buffer::Buffer,
    games::{Direction, State},
    terminal::{Key, Screen},
};
use core::fmt::{self, Write};

pub fn direction(key: Key) -> Option<Direction> {
    match key {
        Key::Up | Key::Byte(b'w' | b'W') => Some(Direction::Up),
        Key::Down | Key::Byte(b's' | b'S') => Some(Direction::Down),
        Key::Left | Key::Byte(b'a' | b'A') => Some(Direction::Left),
        Key::Right | Key::Byte(b'd' | b'D') => Some(Direction::Right),
        _ => None,
    }
}

pub fn line(frame: &mut Buffer<4096>, args: fmt::Arguments<'_>) -> fmt::Result {
    frame.write_fmt(args)?;
    frame.write_str("\x1b[K\r\n")
}

pub fn state_text(state: State) -> &'static str {
    match state {
        State::Playing => "Playing",
        State::Lost => "Lost - r to restart",
        State::Won => "Won - r to restart",
    }
}

pub fn main(name: &str, run: fn() -> os::Result<()>) -> i32 {
    let mut buffer = [0; os::MAX_ARGS];
    let args = os::require(os::args(&mut buffer), name);
    let mut parts = args.split_whitespace().skip(1);
    if let Some(option) = parts.next() {
        os::println!("usage: {}", name);
        return if option == "--help" && parts.next().is_none() {
            0
        } else {
            2
        };
    }
    let result = (|| {
        if !os::is_console(0)? || !os::is_console(1)? {
            os::eprintln!("{}: interactive console input and output required", name);
            return Ok(1);
        }
        let _screen = Screen::enter();
        run()?;
        Ok(0)
    })();
    match result {
        Ok(status) => status,
        Err(error) => {
            os::eprintln!("{}: {}", name, os::error_message(error));
            1
        }
    }
}
