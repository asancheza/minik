#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);

fn main() -> i32 {
    let mut buffer = [0; os::MAX_ARGS];
    let args = os::require(os::args(&mut buffer), "echo: args");
    let text = args
        .find(char::is_whitespace)
        .map_or("", |index| args[index..].trim_start());
    os::println!("{}", text);
    0
}
