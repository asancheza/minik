#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);

fn main() -> i32 {
    let mut args_buffer = [0; os::MAX_ARGS];
    let args = os::require(os::args(&mut args_buffer), "cat: args");
    let mut parts = args.split_whitespace().skip(1);
    let path = parts.next();
    if parts.next().is_some() {
        os::eprintln!("usage: cat [/absolute/path | -]");
        return 2;
    }
    let input = os::require(os::text::Input::open(path), "cat: open");
    let mut buffer = [0; os::FILE_CAPACITY];
    loop {
        let length = os::require(input.read(&mut buffer), "cat: read");
        if length == 0 {
            break;
        }
        os::terminal::print_safe(&buffer[..length]);
    }
    0
}
