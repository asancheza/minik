#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);

fn main() -> i32 {
    let input = os::require(os::argv(), "linux: argv");
    let mut args = os::ArgVector::EMPTY;
    for arg in input.iter().skip(1) {
        os::require(args.push(arg, os::MAX_ARGC), "linux: arguments");
    }
    let Some(program) = args.iter().next() else {
        os::eprintln!("usage: linux PATH [ARG ...] (experimental static Linux x86_64 ABI)");
        return 2;
    };
    let pid = os::require(os::spawn_linux(program, &args, None), "linux: load");
    os::require(os::wait(pid), "linux: wait")
}
