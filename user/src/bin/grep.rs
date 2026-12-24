#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);

fn run(args: &str) -> os::Result<bool> {
    let mut parts = args.split_whitespace().skip(1).peekable();
    let (mut numbers, mut insensitive, mut invert) = (false, false, false);
    while let Some(&part) = parts.peek() {
        if part == "--" {
            parts.next();
            break;
        }
        if !part.starts_with('-') || part == "-" {
            break;
        }
        parts.next();
        for flag in part[1..].bytes() {
            match flag {
                b'n' => numbers = true,
                b'i' => insensitive = true,
                b'v' => invert = true,
                _ => return Err(os::INVALID),
            }
        }
    }
    let pattern = parts.next().ok_or(os::INVALID)?.as_bytes();
    let path = parts.next();
    if parts.next().is_some() {
        return Err(os::INVALID);
    }
    let mut buffer = [0; os::FILE_CAPACITY];
    let input = os::text::Input::open(path)?;
    let mut chunk = [0; 512];
    let (mut size, mut number) = (0, 0);
    let mut matched = false;
    let mut emit = |line: &[u8], number: usize| {
        let found = pattern.is_empty()
            || line.windows(pattern.len()).any(|word| {
                if insensitive {
                    word.eq_ignore_ascii_case(pattern)
                } else {
                    word == pattern
                }
            });
        if found != invert {
            matched = true;
            if numbers {
                os::print!("{}:", number);
            }
            os::text::print(line);
        }
    };
    loop {
        let len = input.read(&mut chunk)?;
        if len == 0 {
            if size > 0 {
                emit(&buffer[..size], number + 1);
            }
            break;
        }
        for &byte in &chunk[..len] {
            if size == buffer.len() {
                return Err(os::TOO_LARGE);
            }
            buffer[size] = byte;
            size += 1;
            if byte == b'\n' {
                number += 1;
                emit(&buffer[..size], number);
                size = 0;
            }
        }
    }
    Ok(matched)
}

fn main() -> i32 {
    let mut args = [0; os::MAX_ARGS];
    let args = os::require(os::args(&mut args), "grep: args");
    match run(args) {
        Ok(true) => 0,
        Ok(false) => 1,
        Err(error) => {
            os::eprintln!("grep: {}", os::error_message(error));
            if error == os::INVALID {
                os::eprintln!("usage: grep [-niv] [--] LITERAL [/PATH | -]");
            }
            2
        }
    }
}
