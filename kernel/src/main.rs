#![no_std]
#![no_main]
// Shared kernel state is protected by the SMP gate; ring 0 remains IF=0.
#![allow(static_mut_refs)]

mod access;
mod arch;
mod audio;
mod audio_input;
mod block;
mod boot;
mod clock;
mod console;
mod descriptor;
mod dhcp;
mod dhcp_packet;
mod display;
mod display_format;
mod elf;
mod fpu;
mod fs;
mod gpu;
mod gpu_protocol;
mod graphical_console;
mod groups;
mod io;
mod irq;
mod job_policy;
mod jobs;
mod linux;
mod macho;
mod macho_dynamic;
mod macho_runtime;
mod memory;
mod native_console;
mod net;
mod process;
mod ps2_packet;
mod pty;
mod rtl8139;
mod scheduler;
mod security;
mod serial;
mod smp;
mod socket;
mod storage;
mod storage5;
mod usb;
mod usb_descriptor;

#[no_mangle]
pub extern "C" fn _start() -> ! {
    serial::init();
    log!("\nMINIK 0.1 | Rust x86_64\n");
    let (map, direct) = boot::responses();
    memory::init(map, direct);
    display::init(map, direct);
    clock::init().expect("calibrate the polled clock");
    security::init_boot_id();
    gpu::init();
    smp::init();
    process::init_stacks();
    arch::init();
    irq::init();
    if let Err(error) = audio::init() {
        log!("audio: AC97 unavailable ({})\n", error);
    }
    usb::init();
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
    jobs::boot(fs::init());
    log!("ramfs: /bin /etc /tmp mounted\n");
    jobs::boot(storage::init());
    irq::enable();
    process::start()
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
    smp::stop_others();
    log!("\nMINIK PANIC: {}\n", info);
    arch::stop()
}
