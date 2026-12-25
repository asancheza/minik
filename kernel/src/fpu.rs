use core::{
    arch::{asm, x86_64::__cpuid},
    ptr,
};

// FXSAVE64's legacy image includes all eight x87 and sixteen XMM registers.
#[derive(Clone, Copy)]
#[repr(C, align(16))]
pub struct State([u8; 512]);

impl State {
    pub const CLEAN: Self = {
        let mut bytes = [0; 512];
        bytes[0] = 0x7f;
        bytes[1] = 0x03;
        bytes[24] = 0x80;
        bytes[25] = 0x1f;
        Self(bytes)
    };
}

static mut ENTRIES: [State; crate::smp::MAX_CPUS] = [State::CLEAN; crate::smp::MAX_CPUS];
static mut RETURNS: [State; crate::smp::MAX_CPUS] = [State::CLEAN; crate::smp::MAX_CPUS];

pub fn init() {
    let required = (1 << 0) | (1 << 24) | (1 << 25) | (1 << 26);
    assert_eq!(
        unsafe { __cpuid(1) }.edx & required,
        required,
        "x87/FXSR/SSE/SSE2 required"
    );
    unsafe {
        let mut cr0: u64;
        let mut cr4: u64;
        asm!("mov {}, cr0", out(reg) cr0, options(nomem, nostack));
        asm!("mov {}, cr4", out(reg) cr4, options(nomem, nostack));
        // Eager ownership: no EM/TS, MP/NE enabled. No unsaved extended state.
        cr0 = (cr0 & !((1 << 2) | (1 << 3))) | (1 << 1) | (1 << 5);
        cr4 = (cr4 & !((1 << 16) | (1 << 18) | (1 << 22) | (1 << 23))) | (1 << 9) | (1 << 10);
        asm!("mov cr0, {}", in(reg) cr0, options(nostack));
        asm!("mov cr4, {}", in(reg) cr4, options(nostack));
        // AMD fast-FXSAVE would omit ring-0 XMM state, breaking eager capture.
        let (low, high): (u32, u32);
        asm!("rdmsr", in("ecx") 0xc000_0080u32, out("eax") low, out("edx") high);
        asm!("wrmsr", in("ecx") 0xc000_0080u32, in("eax") low & !(1 << 14), in("edx") high);
        asm!("fxrstor64 [{}]", in(reg) &State::CLEAN, options(nostack));
    }
    crate::log!(
        "fpu: CPU {} eager x87/SSE2, 512-byte FXSAVE64; OSXSAVE disabled\n",
        crate::smp::cpu()
    );
}

// Before gate acquisition, touch only the caller's CPU-private entry image.
pub fn capture() {
    unsafe {
        asm!("fxsave64 [{}]", in(reg) ptr::addr_of_mut!(ENTRIES[crate::smp::cpu()]), options(nostack));
    }
}

// Caller owns the kernel gate and has validated the original task lease.
pub unsafe fn save_task(target: *mut State) {
    ptr::copy_nonoverlapping(ptr::addr_of!(ENTRIES[crate::smp::cpu()]), target, 1);
}

// Copy before unlocking: no task reference survives the return boundary.
pub unsafe fn restore_task(source: *const State) {
    let target = ptr::addr_of_mut!(RETURNS[crate::smp::cpu()]);
    ptr::copy_nonoverlapping(source, target, 1);
    asm!("fxrstor64 [{}]", in(reg) target, options(nostack));
}
