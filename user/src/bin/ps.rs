#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);

fn main() -> i32 {
    os::println!("PID PPID STATE NAME");
    let mut index = 0;
    while let Some(info) = os::require(os::process_info(index), "ps") {
        let state = match info.state {
            1 => "ready",
            2 => "running",
            3 => "waiting",
            4 => "zombie",
            _ => "invalid",
        };
        os::println!(
            "{} {} {} {}",
            info.pid,
            info.parent,
            state,
            os::require(os::name(&info.name), "ps: name")
        );
        index += 1;
    }
    0
}
