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
                        os::println!("usage: wc [-lwc] /PATH");
                        return 2;
                    }
                }
            }
        } else if path.replace(part).is_some() {
            os::println!("usage: wc [-lwc] /PATH");
            return 2;
        }
    }
    let Some(path) = path else {
        os::println!("usage: wc [-lwc] /PATH");
        return 2;
    };
    if !lines && !words && !bytes {
        lines = true;
        words = true;
        bytes = true;
    }
    let mut buffer = [0; os::FILE_CAPACITY];
    let size = os::require(os::text::read(path, &mut buffer), "wc");
    let data = &buffer[..size];
    if lines {
        os::print!("{} ", data.iter().filter(|b| **b == b'\n').count());
    }
    if words {
        os::print!(
            "{} ",
            data.split(u8::is_ascii_whitespace)
                .filter(|word| !word.is_empty())
                .count()
        );
    }
    if bytes {
        os::print!("{} ", size);
    }
    os::println!("{}", path);
    0
}
