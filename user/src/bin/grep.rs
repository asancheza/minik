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
    let path = parts.next().ok_or(os::INVALID)?;
    if parts.next().is_some() {
        return Err(os::INVALID);
    }
    let mut buffer = [0; os::FILE_CAPACITY];
    let size = os::text::read(path, &mut buffer)?;
    let mut matched = false;
    for (i, line) in buffer[..size].split_inclusive(|b| *b == b'\n').enumerate() {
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
                os::print!("{}:", i + 1);
            }
            os::text::print(line);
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
            os::println!("grep: {}", os::error_message(error));
            if error == os::INVALID {
                os::println!("usage: grep [-niv] [--] LITERAL /PATH");
            }
            2
        }
    }
}
