#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);
fn main() -> i32 {
    let mut buffer = [0; os::MAX_ARGS];
    let args = os::require(os::args(&mut buffer), "mv: args");
    let mut words = args.split_whitespace().skip(1);
    let (Some(source), Some(target), None) = (words.next(), words.next(), words.next()) else {
        os::eprintln!("usage: mv SOURCE DEST (atomic same-filesystem rename)");
        return 2;
    };
    os::require(os::rename(source, target), "mv");
    0
}
