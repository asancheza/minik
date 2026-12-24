#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);

fn main() -> i32 {
    let mut buffer = [0; os::MAX_ARGS];
    let args = os::require(os::args(&mut buffer), "touch: args");
    let Some(path) = args.split_whitespace().nth(1) else {
        os::println!("usage: touch /absolute/path");
        return 1;
    };
    match os::create(path, false) {
        Ok(()) | Err(os::EXISTS) => 0,
        Err(error) => os::fail("touch", error),
    }
}
