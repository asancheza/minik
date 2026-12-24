#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);

fn main() -> i32 {
    let mut args = [0; os::MAX_ARGS];
    let args = os::require(os::args(&mut args), "wc: args");
    let mut lines = false;
    let mut words = false;
    let mut bytes = false;
    let mut path = None;
    for part in args.split_whitespace().skip(1) {
        if part.starts_with('-') && path.is_none() && part.len() > 1 {
            for flag in part[1..].bytes() {
                match flag {
                    b'l' => lines = true,
                    b'w' => words = true,
                    b'c' => bytes = true,
                    _ => {
                        os::eprintln!("usage: wc [-lwc] [/PATH | -]");
                        return 2;
                    }
                }
            }
        } else if path.replace(part).is_some() {
            os::eprintln!("usage: wc [-lwc] [/PATH | -]");
            return 2;
        }
    }
    if !lines && !words && !bytes {
        lines = true;
        words = true;
        bytes = true;
    }
    let mut buffer = [0; os::FILE_CAPACITY];
    let input = os::require(os::text::Input::open(path), "wc: open");
    let (mut size, mut line_count, mut word_count) = (0u64, 0u64, 0u64);
    let mut in_word = false;
    loop {
        let len = os::require(input.read(&mut buffer), "wc: read");
        if len == 0 {
            break;
        }
        size += len as u64;
        for &byte in &buffer[..len] {
            line_count += u64::from(byte == b'\n');
            let word = !byte.is_ascii_whitespace();
            word_count += u64::from(word && !in_word);
            in_word = word;
        }
    }
    if lines {
        os::print!("{} ", line_count);
    }
    if words {
        os::print!("{} ", word_count);
    }
    if bytes {
        os::print!("{} ", size);
    }
    os::println!("{}", path.unwrap_or("-"));
    0
}
