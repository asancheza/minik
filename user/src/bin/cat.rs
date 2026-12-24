#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);

fn main() -> i32 {
    let mut args_buffer = [0; os::MAX_ARGS];
    let args = os::require(os::args(&mut args_buffer), "cat: args");
    let Some(path) = args.split_whitespace().nth(1) else {
        os::println!("usage: cat /absolute/path");
        return 1;
    };
    let mut buffer = [0; os::FILE_CAPACITY];
    let length = os::require(os::read_file(path, &mut buffer), "cat");
    os::require(os::write(&buffer[..length]), "cat: output");
    0
}
