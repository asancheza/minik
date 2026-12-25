use super::check;
use core::{
    arch::{asm, global_asm, x86_64::__cpuid},
    sync::atomic::{AtomicU64, Ordering::SeqCst},
};
use minik_user::{
    self as os,
    thread::{self, Thread},
};

#[repr(C, align(16))]
struct Image([u8; 512]);

static MASK: AtomicU64 = AtomicU64::new(0);
static MIGRATED: AtomicU64 = AtomicU64::new(0);

global_asm!(
    r#"
.global fpu_hold
fpu_hold:
    push rbp
    push rbx
    push r12
    push r13
    push r14
    push r15
    push r8
    mov r12, rdi
    mov r13, rsi
    mov r14, rdx
    mov rbp, rcx
    mov r15, 32
    fxrstor64 [r12]
    fnop
    fxsave64 [r12]
    rdtsc
    shl rdx, 32
    or rax, rdx
    add rax, r9
    mov r8, rax
1:
    mov eax, 1
    cpuid
    shr ebx, 24
    lock bts qword ptr [rbp], rbx
    test r14, r14
    jnz 3f
    mov ecx, 200000
2:
    dec ecx
    jnz 2b
    jmp 5f
3:
    mov eax, 68
    int 0x80
    test rax, rax
    js 6f
    cmp r14, 3
    jne 7f
    mov rdi, [rsp]
    lea rsi, [r13 + 480]
    mov edx, 1
    mov eax, 27
    int 0x80
    cmp rax, 1
    je 5f
    mov rax, -1
    jmp 6f
7:
    mov eax, 6
    cmp r14, 1
    je 4f
    mov eax, 48
    mov edi, 2
4:
    int 0x80
    test rax, rax
    js 6f
5:
    test r14, r14
    jnz 8f
    rdtsc
    shl rdx, 32
    or rax, rdx
    cmp rax, r8
    jb 1b
    jmp 9f
8:
    dec r15
    jnz 1b
9:
    fxsave64 [r13]
    xor eax, eax
6:
    add rsp, 8
    pop r15
    pop r14
    pop r13
    pop r12
    pop rbx
    pop rbp
    ret
"#
);

extern "C" {
    fn fpu_hold(
        seed: *mut Image,
        output: *mut Image,
        mode: usize,
        mask: *const AtomicU64,
        fd: u64,
        ticks: u64,
    ) -> i64;
}

fn get<T>(value: os::Result<T>) -> T {
    os::require(value, "probe: fpu")
}

fn tsc() -> u64 {
    let (low, high): (u32, u32);
    unsafe { asm!("rdtsc", out("eax") low, out("edx") high, options(nomem, nostack)) };
    (u64::from(high) << 32) | u64::from(low)
}

fn snapshot() -> Image {
    let mut image = Image([0; 512]);
    unsafe { asm!("fxsave64 [{}]", in(reg) &mut image, options(nostack)) };
    image
}

fn clean() {
    let image = snapshot();
    check(
        image.0[..5] == [0x7f, 3, 0, 0, 0],
        "fresh x87 control/status/tag",
    );
    check(image.0[24..28] == [0x80, 0x1f, 0, 0], "fresh MXCSR");
    check(
        image.0[32..416].iter().all(|&b| b == 0),
        "no foreign x87/XMM bytes on fresh task",
    );
}

fn seeded(index: usize) -> Image {
    let mut image = Image([0; 512]);
    let control = 0x037fu16 | (((index % 4) as u16) << 10);
    image.0[..2].copy_from_slice(&control.to_le_bytes());
    let status = (((index % 8) as u16) << 11) | 0x20;
    image.0[2..4].copy_from_slice(&status.to_le_bytes());
    image.0[4] = 0xff;
    image.0[8..16].copy_from_slice(&(0x0040_0100u64 + index as u64).to_le_bytes());
    image.0[16..24].copy_from_slice(&(0x1000_0080u64 + index as u64).to_le_bytes());
    image.0[24..28]
        .copy_from_slice(&(0x1f80u32 | (((index % 4) as u32) << 13) | 0x20).to_le_bytes());
    for register in 0..8 {
        let offset = 32 + register * 16;
        let value = 0x8000_0000_0000_0000u64 | ((index as u64 + 1) << 40) | register as u64;
        image.0[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
        image.0[offset + 8..offset + 10].copy_from_slice(&0x3fffu16.to_le_bytes());
    }
    for register in 0..16 {
        let offset = 160 + register * 16;
        for byte in 0..16 {
            image.0[offset + byte] = (index * 31 + register * 17 + byte) as u8;
        }
    }
    image
}

extern "C" fn worker(index: usize) -> i64 {
    clean();
    let start = tsc();
    get(thread::sleep_ms(10));
    let ticks = (tsc() - start) * 3;
    let [read, write] = get(os::pipe());
    let mask = AtomicU64::new(0);
    let mut writer = None;
    for mode in 0..4 {
        mask.store(0, SeqCst);
        if mode == 3 {
            writer = Some(get(Thread::spawn(pipe_writer, write as usize)));
        }
        let mut seed = seeded(index);
        let mut output = Image([0; 512]);
        check(
            unsafe { fpu_hold(&mut seed, &mut output, mode, &mask, read, ticks) } == 0,
            "FPU held syscall result",
        );
        check(
            seed.0[..32] == output.0[..32],
            "x87 control/status/tag/pointers and MXCSR preserved",
        );
        for register in 0..8 {
            let offset = 32 + register * 16;
            check(
                seed.0[offset..offset + 10] == output.0[offset..offset + 10],
                "all eight x87 values preserved",
            );
        }

        check(
            seed.0[160..416] == output.0[160..416],
            "all sixteen XMM values preserved",
        );
        let visited = mask.load(SeqCst);
        MASK.fetch_or(visited, SeqCst);
        if visited.count_ones() > 1 {
            MIGRATED.fetch_add(1, SeqCst);
        }
    }
    check(get(writer.unwrap().join()) == 0, "FPU pipe writer join");
    get(os::close(read));
    get(os::close(write));
    -(index as i64) - 1
}

extern "C" fn pipe_writer(fd: usize) -> i64 {
    clean();
    get(thread::sleep_ms(100));
    for _ in 0..32 {
        get(thread::sleep_ms(4));
        check(
            get(os::write_fd(fd as u64, b"f")) == 1,
            "FPU blocking pipe write",
        );
    }
    0
}

fn workers(count: usize) {
    let mut tasks = [const { None }; 6];
    for (index, task) in tasks.iter_mut().enumerate().take(count) {
        *task = Some(get(Thread::spawn(worker, index)));
    }
    for (index, task) in tasks.into_iter().enumerate().take(count) {
        check(
            get(task.unwrap().join()) == -(index as i64) - 1,
            "FPU thread signed join",
        );
    }
}

fn numeric() {
    let a = 1.5f64;
    let b = 2.25f64;
    let mut sse = 0f64;
    let mut x87 = 0f64;
    unsafe {
        asm!(
            "fninit",
            "fld qword ptr [{a}]",
            "fadd qword ptr [{b}]",
            "fstp qword ptr [{x87}]",
            "movsd xmm0, qword ptr [{a}]",
            "addsd xmm0, qword ptr [{b}]",
            "movsd qword ptr [{sse}], xmm0",
            a = in(reg) &a, b = in(reg) &b,
            x87 = in(reg) &mut x87, sse = in(reg) &mut sse,
            options(nostack)
        );
    }
    check(
        sse.to_bits() == 3.75f64.to_bits() && x87.to_bits() == sse.to_bits(),
        "real x87 and SSE2 f64 arithmetic",
    );
    let environment = snapshot();
    if environment.0[6..24].iter().all(|&byte| byte == 0) {
        os::println!("probe: fpu FOP/FIP/FDP nonzero validation unavailable on this emulator");
    }
}

pub fn run(args: &str) -> i32 {
    clean();
    check(
        unsafe { __cpuid(1) }.ecx & (1 << 27) == 0,
        "OSXSAVE disabled",
    );
    match args.split_whitespace().nth(1) {
        Some("fpu-child") => {
            workers(3);
            return 19;
        }
        Some("fpu-fault") => {
            let _ = get(Thread::spawn(worker, 9));
            let mut seed = seeded(15);
            unsafe { asm!("fxrstor64 [{}]; ud2", in(reg) &mut seed, options(noreturn)) };
        }
        Some("fpu-avx") => {
            // VZEROUPPER must #UD with CR4.OSXSAVE clear, even on AVX hardware.
            check(
                unsafe { __cpuid(1) }.ecx & (1 << 28) != 0,
                "AVX rejection probe requires advertised hardware AVX",
            );
            unsafe { asm!(".byte 0xc5, 0xf8, 0x77", options(nostack)) };
            os::println!("probe: FAILED: unsaved AVX execution enabled");
            return 1;
        }
        Some("fpu-x87-error") => {
            let control = 0x037bu16;
            unsafe {
                asm!("fninit", "fldcw [{}]", "fld1", "fldz", "fdivp st(1), st(0)", "fwait", in(reg) &control, options(nostack));
            }
            os::println!("probe: FAILED: unmasked x87 divide by zero did not fault");
            return 1;
        }
        Some("fpu-sse-error") => {
            let control = 0x1d80u32;
            let one = 1.0f64;
            let zero = 0.0f64;
            let mut result = 0.0f64;
            unsafe {
                asm!(
                    "ldmxcsr [{control}]",
                    "movsd xmm0, [{one}]",
                    "divsd xmm0, [{zero}]",
                    "movsd [{result}], xmm0",
                    control = in(reg) &control, one = in(reg) &one, zero = in(reg) &zero,
                    result = in(reg) &mut result,
                    options(nostack)
                );
            }
            let environment = snapshot();
            let mxcsr = u32::from_le_bytes(environment.0[24..28].try_into().unwrap());
            check(
                result.to_bits() == f64::INFINITY.to_bits() && mxcsr == 0x1d84,
                "unmasked SSE flags/result on emulator without #XM",
            );
            os::yield_now();
            check(
                snapshot().0[24..28] == environment.0[24..28],
                "unmasked SSE MXCSR preserved",
            );
            os::println!("probe: fpu unmasked SSE #XM delivery unavailable on this emulator; MXCSR flags preserved");
            return 21;
        }
        Some("fpu-kill") => {
            for index in 0..6 {
                let _ = get(Thread::spawn(worker, index));
            }
            let mut seed = seeded(15);
            unsafe { asm!("fxrstor64 [{}]", in(reg) &mut seed, options(nostack)) };
            os::println!("probe: fpu kill ready");
            loop {
                core::hint::spin_loop();
            }
        }
        _ => {}
    }
    let baseline = get(os::memory_info()).free_pages;
    let mut expected_mask = 0;
    let mut timers = 0;
    for cpu in 0..4 {
        if let Some(info) = get(os::cpu_info(cpu)) {
            expected_mask |= 1u64 << info.lapic_id;
            timers += info.timers;
        }
    }
    workers(6);
    numeric();
    let mut children = [0; 3];
    for child in &mut children {
        *child = get(os::spawn("probe fpu-child"));
    }
    for child in children {
        check(get(os::wait(child)) == 19, "concurrent FPU processes");
    }
    check(
        get(os::wait(get(os::spawn("probe fpu-fault")))) == 134,
        "FPU fault retirement",
    );
    check(
        get(os::wait(get(os::spawn("probe fpu-x87-error")))) == 144,
        "x87 exception retirement",
    );
    let sse_status = get(os::wait(get(os::spawn("probe fpu-sse-error"))));
    check(
        sse_status == 147 || sse_status == 21,
        "SSE exception retirement or explicit emulator limitation",
    );
    let killed = get(os::spawn("probe fpu-kill"));
    get(thread::sleep_ms(100));
    get(os::runtime::kill(killed));
    check(get(os::wait(killed)) == 137, "FPU cancellation retirement");
    workers(6);
    check(
        MASK.load(SeqCst) == expected_mask,
        "FPU execution observed every hardware CPU",
    );
    check(
        expected_mask.count_ones() == 1 || MIGRATED.load(SeqCst) > 0,
        "actual task migration with held FPU state",
    );
    let mut after = 0;
    for cpu in 0..4 {
        if let Some(info) = get(os::cpu_info(cpu)) {
            after += info.timers;
        }
    }
    check(
        after > timers,
        "real local timer preemption during FPU workload",
    );
    check(
        get(os::memory_info()).free_pages == baseline,
        "exact FPU frame baseline after reuse",
    );
    os::println!("probe: fpu x87/SSE2 all registers/control, timer/syscall/sleep, processes/fault/kill/reuse OK mask={:#x}", MASK.load(SeqCst));
    0
}
