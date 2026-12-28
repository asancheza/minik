#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);

const USAGE: &str = "usage: cat [-nbs] [--] [PATH|-]\n  -n number lines; -b number nonempty lines (overrides -n)\n  -s squeeze repeated empty lines; no PATH or - reads stdin.";

fn run(path: Option<&str>, numbers: bool, nonempty: bool, squeeze: bool) -> os::Result<()> {
    let input = os::text::Input::open(path)?;
    let mut buffer = [0; os::FILE_CAPACITY];
    let (mut start, mut blank, mut number) = (true, false, 0u64);
    loop {
        let length = input.read(&mut buffer)?;
        if length == 0 {
            break;
        }
        let mut at = 0;
        while at < length {
            if start {
                let empty = buffer[at] == b'\n';
                if empty && squeeze && blank {
                    at += 1;
                    continue;
                }
                blank = empty;
                if numbers && (!nonempty || !empty) {
                    number += 1;
                    os::print!("{:6}\t", number);
                }
            }
            let end = buffer[at..length]
                .iter()
                .position(|&b| b == b'\n')
                .map_or(length, |offset| at + offset + 1);
            os::terminal::print_safe(&buffer[at..end]);
            start = buffer[end - 1] == b'\n';
            at = end;
        }
    }
    Ok(())
}

fn main() -> i32 {
    let argv = os::require(os::arguments::argv(), "cat: argv");
    let mut parts = argv.iter().skip(1).peekable();
    let (mut numbers, mut nonempty, mut squeeze) = (false, false, false);
    while let Some(&part) = parts.peek() {
        if part == "--help" {
            os::println!("{}", USAGE);
            return 0;
        }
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
                b'b' => nonempty = true,
                b's' => squeeze = true,
                _ => {
                    os::eprintln!("cat: unknown option\n{}", USAGE);
                    return 2;
                }
            }
        }
    }
    let path = parts.next();
    if parts.next().is_some() {
        os::eprintln!("{}", USAGE);
        return 2;
    }
    match run(path, numbers || nonempty, nonempty, squeeze) {
        Ok(()) => 0,
        Err(error) => {
            os::eprintln!("cat: {}", os::error_message(error));
            1
        }
    }
}
