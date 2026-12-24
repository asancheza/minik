#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);

fn main() -> i32 {
    let mut args = [0; os::MAX_ARGS];
    let args = os::require(os::args(&mut args), "tail: args");
    let Ok((path, count)) = os::text::counted_path(args) else {
        os::eprintln!("usage: tail [-n COUNT] [/PATH | -]");
        return 2;
    };
    // Keep the preceding delimiter too, so an exactly 4096-byte suffix fits.
    let mut data = [0; os::FILE_CAPACITY + 1];
    let capacity = data.len();
    let input = os::require(os::text::Input::open(path), "tail: open");
    let mut chunk = [0; 512];
    let mut total = 0usize;
    loop {
        let len = os::require(input.read(&mut chunk), "tail: read");
        if len == 0 {
            break;
        }
        for &byte in &chunk[..len] {
            data[total % capacity] = byte;
            total = total
                .checked_add(1)
                .unwrap_or_else(|| os::fail("tail", os::TOO_LARGE));
        }
    }
    let size = total.min(data.len());
    if total > data.len() {
        data.rotate_left(total % capacity);
    }
    let mut complete = total <= data.len();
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
            .map_or(0, |(i, _)| {
                complete = true;
                i + 1
            })
    };
    if count > 0 && (!complete || size - start > os::FILE_CAPACITY) {
        os::fail("tail: retained lines exceed 4096 bytes", os::TOO_LARGE);
    }
    os::text::print(&data[start..size]);
    0
}
