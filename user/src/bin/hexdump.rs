#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);
fn main() -> i32 {
    let mut args_buffer = [0; os::MAX_ARGS];
    let args = os::require(os::args(&mut args_buffer), "hexdump: args");
    let mut words = args.split_whitespace().skip(1);
    let path = words.next();
    if words.next().is_some() {
        os::eprintln!("usage: hexdump [FILE|-]");
        return 2;
    }
    let input = os::require(os::text::Input::open(path), "hexdump: open");
    let mut offset = 0usize;
    loop {
        let mut bytes = [0; 16];
        let mut n = 0;
        while n < bytes.len() {
            let count = os::require(input.read(&mut bytes[n..]), "hexdump: read");
            if count == 0 {
                break;
            }
            n += count;
        }
        if n == 0 {
            break;
        }
        os::print!("{:08x}:", offset);
        for b in &bytes[..n] {
            os::print!(" {:02x}", b);
        }
        os::println!();
        offset = os::require(
            offset.checked_add(n).ok_or(os::TOO_LARGE),
            "hexdump: offset",
        );
    }
    os::println!("{:08x}", offset);
    0
}
