use core::{
    arch::{asm, global_asm},
    mem::size_of,
    ptr,
};

#[derive(Clone, Copy)]
#[repr(C)]
pub struct Frame {
    pub r15: u64,
    pub r14: u64,
    pub r13: u64,
    pub r12: u64,
    pub r11: u64,
    pub r10: u64,
    pub r9: u64,
    pub r8: u64,
    pub rsi: u64,
    pub rdi: u64,
    pub rbp: u64,
    pub rdx: u64,
    pub rcx: u64,
    pub rbx: u64,
    pub rax: u64,
    pub vector: u64,
    pub error: u64,
    pub rip: u64,
    pub cs: u64,
    pub rflags: u64,
    pub rsp: u64,
    pub ss: u64,
}

impl Frame {
    pub const EMPTY: Self = Self {
        r15: 0,
        r14: 0,
        r13: 0,
        r12: 0,
        r11: 0,
        r10: 0,
        r9: 0,
        r8: 0,
        rsi: 0,
        rdi: 0,
        rbp: 0,
        rdx: 0,
        rcx: 0,
        rbx: 0,
        rax: 0,
        vector: 0,
        error: 0,
        rip: 0,
        cs: 0x1b,
        rflags: 0x202,
        rsp: 0,
        ss: 0x23,
    };
}

#[repr(C, packed)]
#[derive(Clone, Copy)]
struct Gate {
    low: u16,
    selector: u16,
    ist: u8,
    attributes: u8,
    middle: u16,
    high: u32,
    reserved: u32,
}

impl Gate {
    const EMPTY: Self = Self {
        low: 0,
        selector: 0,
        ist: 0,
        attributes: 0,
        middle: 0,
        high: 0,
        reserved: 0,
    };

    fn new(address: u64, user: bool) -> Self {
        Self {
            low: address as u16,
            selector: 8,
            ist: 0,
            attributes: if user { 0xee } else { 0x8e },
            middle: (address >> 16) as u16,
            high: (address >> 32) as u32,
            reserved: 0,
        }
    }
}

#[repr(C, packed)]
struct Descriptor {
    limit: u16,
    base: u64,
}

#[repr(align(16))]
struct TaskState([u8; 104]);

static mut TSS: [TaskState; crate::smp::MAX_CPUS] =
    [const { TaskState([0; 104]) }; crate::smp::MAX_CPUS];
static mut GDT: [[u64; 7]; crate::smp::MAX_CPUS] = [[0; 7]; crate::smp::MAX_CPUS];
static mut IDT: [Gate; 256] = [Gate::EMPTY; 256];
static mut EMERGENCY: [[u64; 2]; crate::smp::MAX_CPUS] = [[0; 2]; crate::smp::MAX_CPUS];
// SYSCALL does not switch stacks. Each CPU owns a top and saved user RSP.
static mut SYSCALL_STACKS: [[u64; 2]; crate::smp::MAX_CPUS] = [[0; 2]; crate::smp::MAX_CPUS];

extern "C" {
    static trap_table: [u64; 32];
    fn syscall_entry();
    fn syscall64_entry();
    fn trap32();
    fn trap33();
    static device_trap_table: [u64; 16];
    fn trap255();
    pub fn enter_user(frame: *const Frame) -> !;
}

pub fn init() {
    crate::fpu::init();
    unsafe {
        asm!("cli", options(nomem, nostack));
        let cpu = crate::smp::cpu();
        if cpu == 0 {
            crate::io::outb(0x21, 0xff);
            crate::io::outb(0xa1, 0xff);
            let emergency = core::array::from_fn(|owner| {
                core::array::from_fn(|index| crate::memory::kernel_stack(36 + owner * 2 + index, 4))
            });
            EMERGENCY = emergency;
        }

        let tss = ptr::addr_of_mut!(TSS[cpu].0) as *mut u8;
        for index in 0..2 {
            ptr::write_unaligned(tss.add(36 + index * 8).cast::<u64>(), EMERGENCY[cpu][index]);
        }
        ptr::write_unaligned(tss.add(102) as *mut u16, size_of::<TaskState>() as u16);
        let base = tss as u64;
        GDT[cpu] = [
            0,
            0x00af9a000000ffff,
            0x00cf92000000ffff,
            0x00affa000000ffff,
            0x00cff2000000ffff,
            103 | ((base & 0xffffff) << 16) | (0x89 << 40) | (((base >> 24) & 0xff) << 56),
            base >> 32,
        ];
        let gdtr = Descriptor {
            limit: (size_of::<[u64; 7]>() - 1) as u16,
            base: ptr::addr_of!(GDT[cpu]) as u64,
        };
        asm!(
            "lgdt [{}]",
            "push 8",
            "lea rax, [rip + 2f]",
            "push rax",
            "retfq",
            "2:",
            "mov ax, 16",
            "mov ds, ax",
            "mov es, ax",
            "mov ss, ax",
            "xor eax, eax",
            "mov fs, ax",
            "mov gs, ax",
            "mov ax, 40",
            "ltr ax",
            in(reg) &gdtr,
            out("rax") _,
        );
        if cpu == 0 {
            for index in 0..32 {
                IDT[index] = Gate::new(trap_table[index], false);
            }
            IDT[2].ist = 1;
            IDT[8].ist = 2;
            IDT[14].ist = 2;
            IDT[128] = Gate::new(syscall_entry as usize as u64, true);
            IDT[32] = Gate::new(trap32 as usize as u64, false);
            IDT[33] = Gate::new(trap33 as usize as u64, false);
            for index in 0..16 {
                IDT[48 + index] = Gate::new(device_trap_table[index], false);
            }
            IDT[255] = Gate::new(trap255 as usize as u64, false);
        }
        let idtr = Descriptor {
            limit: (size_of::<[Gate; 256]>() - 1) as u16,
            base: ptr::addr_of!(IDT) as u64,
        };
        asm!("lidt [{}]", in(reg) &idtr, options(readonly, nostack));

        // NX protects user data pages; WP enforces read-only mappings in ring 0 too.
        asm!(
            "mov ecx, 0xc0000080",
            "rdmsr",
            "or eax, 0x801",
            "wrmsr",
            "mov rax, cr0",
            "or rax, 0x10000",
            "mov cr0, rax",
            out("rax") _, out("rcx") _, out("rdx") _,
        );
        for (msr, value) in [
            (0xc000_0081u32, 8u64 << 32),
            (0xc000_0082, syscall64_entry as usize as u64),
            (0xc000_0084, 0x44700u64),
            (0xc000_0101, 0),
            (0xc000_0102, ptr::addr_of!(SYSCALL_STACKS[cpu]) as u64),
        ] {
            asm!(
                "wrmsr",
                in("ecx") msr,
                in("eax") value as u32,
                in("edx") (value >> 32) as u32,
                options(nostack),
            );
        }
    }
}

pub fn idle() {
    // STI's interrupt shadow makes the check-to-halt transition atomic.
    unsafe { asm!("sti; hlt; cli", options(nomem, nostack)) };
}

pub fn kernel_stack(top: u64) {
    unsafe {
        SYSCALL_STACKS[crate::smp::cpu()][0] = top;
        ptr::write_unaligned(
            (ptr::addr_of_mut!(TSS[crate::smp::cpu()].0) as *mut u8).add(4) as *mut u64,
            top,
        );
    }
}

pub fn fs_base(base: u64) {
    unsafe {
        asm!("wrmsr", in("ecx") 0xc0000100u32, in("eax") base as u32,
             in("edx") (base >> 32) as u32, options(nostack));
    }
}

pub fn read_fs_base() -> u64 {
    let low: u32;
    let high: u32;
    unsafe {
        asm!("rdmsr", in("ecx") 0xc0000100u32, out("eax") low, out("edx") high, options(nostack));
    }
    (high as u64) << 32 | low as u64
}

pub fn fault_address() -> u64 {
    let address;
    unsafe { asm!("mov {}, cr2", out(reg) address, options(nomem, nostack)) };
    address
}

pub fn stop() -> ! {
    crate::smp::stop_others();
    stop_local()
}

pub fn stop_local() -> ! {
    loop {
        unsafe { asm!("cli; hlt", options(nomem, nostack)) };
    }
}

pub fn poweroff() -> ! {
    crate::smp::stop_others();
    unsafe {
        asm!("out dx, eax", in("dx") 0xf4u16, in("eax") 0x10u32, options(nomem, nostack));
        asm!("out dx, ax", in("dx") 0x604u16, in("ax") 0x2000u16, options(nomem, nostack));
    }
    stop()
}

global_asm!(
    r#"
.section .text
.macro noerr number
.global trap\number
trap\number:
    push 0
    push \number
    jmp trap_common
.endm
.macro err number
.global trap\number
trap\number:
    push \number
    jmp trap_common
.endm
noerr 0
noerr 1
.global trap2
trap2:
    cli
    and rsp, -16
    call nmi_stop
noerr 3
noerr 4
noerr 5
noerr 6
noerr 7
err 8
noerr 9
err 10
err 11
err 12
err 13
err 14
noerr 15
noerr 16
err 17
noerr 18
noerr 19
noerr 20
err 21
noerr 22
noerr 23
noerr 24
noerr 25
noerr 26
noerr 27
noerr 28
err 29
err 30
noerr 31
noerr 32
noerr 33
noerr 48
noerr 49
noerr 50
noerr 51
noerr 52
noerr 53
noerr 54
noerr 55
noerr 56
noerr 57
noerr 58
noerr 59
noerr 60
noerr 61
noerr 62
noerr 63
noerr 255

.global syscall_entry
syscall_entry:
    push 0
    push 128
    jmp trap_common
.global syscall64_entry
syscall64_entry:
    swapgs
    mov gs:[8], rsp
    mov rsp, gs:[0]
    push 0x23
    push qword ptr gs:[8]
    push r11
    push 0x1b
    push rcx
    push 0
    push 129
    swapgs
trap_common:
    cld
    push rax
    push rbx
    push rcx
    push rdx
    push rbp
    push rdi
    push rsi
    push r8
    push r9
    push r10
    push r11
    push r12
    push r13
    push r14
    push r15
    mov rdi, rsp
    cmp qword ptr [rsp + 120], 48
    jb 5f
    cmp qword ptr [rsp + 120], 63
    ja 5f
    and rsp, -16
    call device_irq
    mov rsp, rax
    jmp restore_frame
5:
    test byte ptr [rsp + 144], 3
    jz 3f
    and rsp, -16
    call trap_stack
    mov rsp, rax
    mov rdi, rax
3:
    and rsp, -16
    call handle_trap
    test byte ptr [rax + 144], 3
    jz 4f
    mov rdi, rax
    call leave_kernel
4:
    mov rsp, rax
    jmp restore_frame

.global enter_user
enter_user:
    and rsp, -16
    call leave_kernel
    mov rdi, rax
    mov rsp, rdi
restore_frame:
    pop r15
    pop r14
    pop r13
    pop r12
    pop r11
    pop r10
    pop r9
    pop r8
    pop rsi
    pop rdi
    pop rbp
    pop rdx
    pop rcx
    pop rbx
    pop rax
    add rsp, 16
    iretq

.section .rodata
.global trap_table
trap_table:
.quad trap0, trap1, trap2, trap3, trap4, trap5, trap6, trap7
.quad trap8, trap9, trap10, trap11, trap12, trap13, trap14, trap15
.quad trap16, trap17, trap18, trap19, trap20, trap21, trap22, trap23
.quad trap24, trap25, trap26, trap27, trap28, trap29, trap30, trap31
.global device_trap_table
device_trap_table:
.quad trap48, trap49, trap50, trap51, trap52, trap53, trap54, trap55
.quad trap56, trap57, trap58, trap59, trap60, trap61, trap62, trap63
"#
);
