#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);

fn main() -> i32 {
    let mut args = [0; os::MAX_ARGS];
    if os::require(os::args(&mut args), "free: args")
        .split_whitespace()
        .count()
        != 1
    {
        os::println!("usage: free");
        return 2;
    }
    let memory = os::require(os::memory_info(), "free");
    let used = os::require(
        memory
            .total_pages
            .checked_sub(memory.free_pages)
            .ok_or(os::INVALID),
        "free: counters",
    );
    let kib = os::PAGE_SIZE as u64 / 1024;
    os::println!("           total        used        free (KiB)");
    os::println!(
        "Mem: {:11} {:11} {:11}",
        memory.total_pages * kib,
        used * kib,
        memory.free_pages * kib
    );
    os::println!(
        "Processes: {} | no swap, cache accounting or per-process RSS",
        memory.processes
    );
    0
}
