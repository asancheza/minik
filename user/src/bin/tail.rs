#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);

fn main() -> i32 {
    let mut args = [0; os::MAX_ARGS];
    let args = os::require(os::args(&mut args), "tail: args");
    let Ok((path, count)) = os::text::counted_path(args) else {
        os::println!("usage: tail [-n COUNT] /PATH");
        return 2;
    };
    let mut data = [0; os::FILE_CAPACITY];
    let size = os::require(os::text::read(path, &mut data), "tail");
    let start = if count == 0 {
        size
    } else {
        let end = size - usize::from(size > 0 && data[size - 1] == b'\n');
        data[..end]
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, b)| **b == b'\n')
            .nth(count - 1)
            .map_or(0, |(i, _)| i + 1)
    };
    os::text::print(&data[start..size]);
    0
}
