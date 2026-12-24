#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);

fn main() -> i32 {
    let mut buffer = [0; os::MAX_ARGS];
    let args = os::require(os::args(&mut buffer), "mkdir: args");
    let Some(path) = args.split_whitespace().nth(1) else {
        os::println!("usage: mkdir /absolute/path");
        return 1;
    };
    os::require(os::create(path, true), "mkdir");
    0
}
