#![no_std]
#![no_main]
// One CPU; interrupt gates keep all kernel code nonpreemptible. No references
// survive a task switch. Idle IRQs only acknowledge the timer and return.
#![allow(static_mut_refs)]

mod access;
mod arch;
mod block;
mod boot;
mod clock;
mod descriptor;
mod fs;
mod groups;
mod io;
mod memory;
mod net;
mod process;
mod rtl8139;
mod security;
mod serial;
mod socket;
mod storage;

#[no_mangle]
pub extern "C" fn _start() -> ! {
    serial::init();
    log!("\nMINIK 0.1 | Rust x86_64\n");
    let (map, direct) = boot::responses();
    arch::init();
    memory::init(map, direct);
    clock::init().expect("calibrate the polled clock");
    groups::init();
    match net::init() {
        Ok(()) => log!("network: RTL8139, IPv4 10.0.2.15/24, gateway 10.0.2.2\n"),
        Err(error) => log!("network: unavailable (error {})\n", error),
    }
    let (total, free) = memory::stats();
    log!(
        "memory: {} usable pages, {} free (4 KiB/page)\n",
        total,
        free
    );
    fs::init();
    log!("ramfs: /bin /etc /tmp mounted\n");
    storage::init();
    process::start()
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
    log!("\nMINIK PANIC: {}\n", info);
    arch::stop()
}
