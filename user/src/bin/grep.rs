#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);

const USAGE: &str = "usage: grep [-nivcq] [-e LITERAL]... [--] [LITERAL] [PATH|-]\n  Literal bytes, not regex; -e patterns combine with OR, -v inverts that result\n  -c counts selected lines; -q stops at first selected line (overrides -c/-n)\n  Exit 0 selected, 1 none, 2 error; lines at most 4096 bytes including newline.";

fn run(argv: &os::ArgVector) -> os::Result<bool> {
    let mut parts = argv.iter().skip(1).peekable();
    let (mut numbers, mut insensitive, mut invert, mut count, mut quiet) =
        (false, false, false, false, false);
    let mut patterns = [""; os::MAX_ARGC];
    let mut pattern_count = 0;
    while let Some(&part) = parts.peek() {
        if part == "--help" {
            os::println!("{}", USAGE);
            return Ok(true);
        }
        if part == "--" {
            parts.next();
            break;
        }
        if !part.starts_with('-') || part == "-" {
            break;
        }
        parts.next();
        let mut flags = part[1..].char_indices();
        while let Some((index, flag)) = flags.next() {
            match flag {
                'n' => numbers = true,
                'i' => insensitive = true,
                'v' => invert = true,
                'c' => count = true,
                'q' => quiet = true,
                'e' => {
                    patterns[pattern_count] = if index + 2 < part.len() {
                        &part[index + 2..]
                    } else {
                        parts.next().ok_or(os::INVALID)?
                    };
                    pattern_count += 1;
                    break;
                }
                _ => return Err(os::INVALID),
            }
        }
    }
    if pattern_count == 0 {
        patterns[0] = parts.next().ok_or(os::INVALID)?;
        pattern_count = 1;
    }
    let path = parts.next();
    if parts.next().is_some() {
        return Err(os::INVALID);
    }
    let mut buffer = [0; os::FILE_CAPACITY];
    let input = os::text::Input::open(path)?;
    let mut chunk = [0; 512];
    let (mut size, mut number) = (0, 0);
    let mut selected = 0u64;
    let mut emit = |line: &[u8], number: usize| {
        let content = line.strip_suffix(b"\n").unwrap_or(line);
        let found = patterns[..pattern_count].iter().any(|pattern| {
            let pattern = pattern.as_bytes();
            pattern.is_empty()
                || content.windows(pattern.len()).any(|word| {
                    if insensitive {
                        word.eq_ignore_ascii_case(pattern)
                    } else {
                        word == pattern
                    }
                })
        });
        if found != invert {
            selected += 1;
            if quiet {
                return true;
            }
            if !count {
                if numbers {
                    os::print!("{}:", number);
                }
                os::text::print(line);
            }
        }
        false
    };
    loop {
        let len = input.read(&mut chunk)?;
        if len == 0 {
            if size > 0 {
                if emit(&buffer[..size], number + 1) {
                    return Ok(true);
                }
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
                if emit(&buffer[..size], number) {
                    return Ok(true);
                }
                size = 0;
            }
        }
    }
    if count && !quiet {
        os::println!("{}", selected);
    }
    Ok(selected != 0)
}

fn main() -> i32 {
    let argv = os::require(os::arguments::argv(), "grep: argv");
    match run(&argv) {
        Ok(true) => 0,
        Ok(false) => 1,
        Err(error) => {
            os::eprintln!("grep: {}", os::error_message(error));
            if error == os::INVALID {
                os::eprintln!("{}", USAGE);
            }
            2
        }
    }
}
