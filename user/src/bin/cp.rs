#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);
fn main() -> i32 {
    let mut buffer = [0; os::MAX_ARGS];
    let args = os::require(os::args(&mut buffer), "cp: args");
    let mut words = args.split_whitespace().skip(1);
    let (Some(source), Some(target), None) = (words.next(), words.next(), words.next()) else {
        os::eprintln!("usage: cp SOURCE NEW_DEST (no overwrite)");
        return 2;
    };
    let input = os::require(os::open(source, os::OPEN_READ), "cp: source");
    let stat = os::require(os::filetools::regular(input), "cp: source");
    os::require(os::filetools::absent(target), "cp: destination");
    let limit = os::require(os::file_limit(target), "cp: capacity");
    if stat.size > limit as u64 {
        os::eprintln!("cp: destination capacity exceeded");
        return 1;
    }
    let output = os::require(
        os::open(target, os::OPEN_WRITE | os::OPEN_CREATE),
        "cp: destination",
    );
    let dest = os::require(os::filetools::regular(output), "cp: destination");
    if dest.node == stat.node || dest.size != 0 {
        os::eprintln!("cp: destination changed");
        return 1;
    }
    os::require(
        os::filetools::copy_exact(input, output, stat.size as usize),
        "cp: copy",
    );
    os::require(os::close(output), "cp: close");
    os::require(os::close(input), "cp: close");
    0
}
