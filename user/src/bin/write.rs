#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);

fn main() -> i32 {
    let mut buffer = [0; os::MAX_ARGS];
    let args = os::require(os::args(&mut buffer), "write: args");
    let rest = args
        .find(char::is_whitespace)
        .map_or("", |index| args[index..].trim_start());
    let path_end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    let (path, text) = rest.split_at(path_end);
    if path.is_empty() {
        os::println!("usage: write /absolute/path text");
        return 1;
    }
    match os::create(path, false) {
        Ok(()) | Err(os::EXISTS) => {}
        Err(error) => os::fail("write: create", error),
    }
    os::require(os::write_file(path, text.trim_start().as_bytes()), "write");
    0
}
