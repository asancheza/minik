#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);

fn main() -> i32 {
    let mut args = [0; os::MAX_ARGS];
    let args = os::require(os::args(&mut args), "head: args");
    let Ok((path, count)) = os::text::counted_path(args) else {
        os::eprintln!("usage: head [-n COUNT] [/PATH | -]");
        return 2;
    };
    let mut data = [0; os::FILE_CAPACITY];
    let input = os::require(os::text::Input::open(path), "head: open");
    let mut remaining = count;
    let mut last = None;
    while remaining > 0 {
        let size = os::require(input.read(&mut data), "head: read");
        if size == 0 {
            break;
        }
        let mut end = size;
        for (index, &byte) in data[..size].iter().enumerate() {
            if byte == b'\n' {
                remaining -= 1;
                if remaining == 0 {
                    end = index + 1;
                    break;
                }
            }
        }
        os::terminal::print_safe(&data[..end]);
        last = data[..end].last().copied();
    }
    if os::require(os::is_console(1), "head: output") && last.is_some_and(|b| b != b'\n') {
        os::println!();
    }
    0
}
