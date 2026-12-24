#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);

fn main() -> i32 {
    let info = os::require(os::memory_info(), "mem");
    os::println!(
        "pages: total={} free={} processes={}",
        info.total_pages,
        info.free_pages,
        info.processes
    );
    let memory = os::require(os::allocate_pages(1), "mem: allocate");
    unsafe {
        for index in 0..os::PAGE_SIZE {
            if memory.add(index).read_volatile() != 0 {
                os::println!("mem: page not zeroed");
                return 1;
            }
        }
        memory.write_volatile(0x5a);
        memory.add(os::PAGE_SIZE - 1).write_volatile(0xa5);
        if memory.read_volatile() != 0x5a || memory.add(os::PAGE_SIZE - 1).read_volatile() != 0xa5 {
            os::println!("mem: page read/write failed");
            return 1;
        }
    }
    os::println!("allocation: zeroed page, read/write OK; reclaimed on process exit");
    0
}
