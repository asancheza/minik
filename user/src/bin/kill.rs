#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);

fn main() -> i32 {
    let mut buffer = [0; os::MAX_ARGS];
    let args = os::require(os::args(&mut buffer), "kill: args");
    let mut words = args.split_whitespace().skip(1);
    let pid = words.next().and_then(|s| s.parse::<u64>().ok());
    if pid.is_none() || words.next().is_some() {
        os::println!("usage: kill PID (native cancellation, status 137)");
        return 1;
    }
    os::require(os::runtime::kill(pid.unwrap()), "kill: cancellation");
    0
}
