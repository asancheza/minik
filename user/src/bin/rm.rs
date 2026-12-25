#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);
fn main() -> i32 {
    let mut buffer = [0; os::MAX_ARGS];
    let args = os::require(os::args(&mut buffer), "rm: args");
    let mut words = args.split_whitespace().skip(1);
    let first = words.next();
    let directory = first == Some("-d");
    let path = if directory { words.next() } else { first };
    let Some(path) = path else {
        os::eprintln!("usage: rm [-d] PATH (empty directories only)");
        return 2;
    };
    if words.next().is_some() || path.starts_with('-') {
        os::eprintln!("usage: rm [-d] PATH (no recursion)");
        return 2;
    }
    let stat = os::require(os::control::stat(path), "rm: stat");
    if stat.kind == 1 && !directory {
        os::eprintln!("rm: directory requires -d; no recursion");
        return 1;
    }
    os::require(os::unlink(path), "rm");
    0
}
