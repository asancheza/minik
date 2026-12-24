#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);

fn main() -> i32 {
    let mut buffer = [0; os::MAX_ARGS];
    let args = os::require(os::args(&mut buffer), "fault: args");
    match args.split_whitespace().nth(1) {
        Some("kernel") => unsafe {
            os::println!("fault: attempting a ring-3 read of kernel memory");
            core::arch::asm!("mov rax, [rax]", inout("rax") 0xffff_ffff_8000_0000u64 => _);
        },
        Some("nx") => unsafe {
            let page = os::require(os::allocate_pages(1), "fault: allocate");
            page.write_volatile(0xc3);
            os::println!("fault: attempting execution from a non-executable heap page");
            core::arch::asm!("call rax", in("rax") page, clobber_abi("C"));
        },
        _ => unsafe {
            os::println!("fault: deliberate invalid instruction");
            core::arch::asm!("ud2", options(noreturn));
        },
    }
    os::println!("fault: ERROR: isolation failed");
    1
}
