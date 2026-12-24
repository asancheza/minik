#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);

fn main() -> i32 {
    let mut args = [0; os::MAX_ARGS];
    let args = os::require(os::args(&mut args), "head: args");
    let Ok((path, count)) = os::text::counted_path(args) else {
        os::println!("usage: head [-n COUNT] /PATH");
        return 2;
    };
    let mut data = [0; os::FILE_CAPACITY];
    let size = os::require(os::text::read(path, &mut data), "head");
    let end = if count == 0 {
        0
    } else {
        data[..size]
            .iter()
            .enumerate()
            .filter(|(_, b)| **b == b'\n')
            .nth(count - 1)
            .map_or(size, |(i, _)| i + 1)
    };
    os::text::print(&data[..end]);
    0
}
