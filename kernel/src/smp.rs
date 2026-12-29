use core::{
    arch::{asm, x86_64::__cpuid},
    ptr,
    sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::*},
};

use crate::arch::Frame;

pub const MAX_CPUS: usize = 4;
const STACK_SIZE: usize = 64 * 1024;
const STACK_CANARY: u64 = 0x6d69_6e69_6b73_746b;
const STACK_FILL: u8 = 0xa5;
static COUNT: AtomicUsize = AtomicUsize::new(1);
static IDS: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(u32::MAX) }; MAX_CPUS];
static ONLINE: [AtomicBool; MAX_CPUS] = [const { AtomicBool::new(false) }; MAX_CPUS];
static PARKED: [AtomicBool; MAX_CPUS] = [const { AtomicBool::new(false) }; MAX_CPUS];
static IDLE: [AtomicBool; MAX_CPUS] = [const { AtomicBool::new(false) }; MAX_CPUS];
static ENTRY_US: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static ENTRIES: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static TIMERS: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static IPIS: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static DISPATCHES: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static GATE_ACQUISITIONS: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static GATE_WAIT_US: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static GATE_WAIT_MAX_US: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static GATE_HOLD_US: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static GATE_HOLD_MAX_US: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static GATE_START_US: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static NEXT_TICKET: AtomicUsize = AtomicUsize::new(1);
static SERVING: AtomicUsize = AtomicUsize::new(0);
static OWNER: AtomicUsize = AtomicUsize::new(0);
static BOOT_READY: AtomicBool = AtomicBool::new(false);
static FATAL: AtomicBool = AtomicBool::new(false);
static STOPPED: [AtomicBool; MAX_CPUS] = [const { AtomicBool::new(false) }; MAX_CPUS];
static mut LAPIC: *mut u32 = ptr::null_mut();
static mut TIMER_COUNT: u32 = 0;

static mut STACKS: [u64; MAX_CPUS] = [0; MAX_CPUS];

fn check_stack(index: usize) {
    for word in 0..32 {
        assert_eq!(
            unsafe {
                ((STACKS[index] - STACK_SIZE as u64) as *const u64)
                    .add(word)
                    .read_volatile()
            },
            STACK_CANARY,
            "CPU {} dispatch stack overflow",
            index
        );
    }
}

pub fn report_stacks() {
    stop_others();
    let tops = unsafe { STACKS };
    for (index, top) in tops.into_iter().enumerate().take(count()) {
        check_stack(index);
        let stack = (top - STACK_SIZE as u64) as *const u8;
        let unused = (256..STACK_SIZE)
            .find(|&offset| unsafe { stack.add(offset).read_volatile() != STACK_FILL })
            .unwrap_or(STACK_SIZE);
        assert!(
            unused >= 8192,
            "CPU {} dispatch stack margin below 8 KiB",
            index
        );
        crate::log!(
            "smp: CPU {} dispatch stack used={} budget={} margin={}\n",
            index,
            STACK_SIZE - unused,
            STACK_SIZE,
            unused
        );
    }
}

pub fn count() -> usize {
    COUNT.load(Acquire)
}

pub fn bsp_id() -> u32 {
    IDS[0].load(Acquire)
}

pub fn device_eoi() {
    unsafe { write(0xb0, 0) };
}

pub fn cpu() -> usize {
    let id = unsafe { __cpuid(1) }.ebx >> 24;
    (0..count())
        .find(|&index| IDS[index].load(Relaxed) == id)
        .expect("unregistered LAPIC ID")
}

unsafe fn read(offset: usize) -> u32 {
    ptr::read_volatile(LAPIC.add(offset / 4))
}

unsafe fn write(offset: usize, value: u32) {
    ptr::write_volatile(LAPIC.add(offset / 4), value);
    let _ = read(0x20);
}

pub fn init() {
    let tops = core::array::from_fn(|index| {
        let top = crate::memory::kernel_stack(index, STACK_SIZE / 4096);
        unsafe {
            let stack = (top - STACK_SIZE as u64) as *mut u8;
            ptr::write_bytes(stack, STACK_FILL, STACK_SIZE);
            for word in 0..32 {
                stack.cast::<u64>().add(word).write(STACK_CANARY);
            }
        }
        top
    });
    unsafe { STACKS = tops };
    let topology = crate::boot::multiprocessors();
    assert!(
        (1..=MAX_CPUS as u64).contains(&topology.count),
        "unsupported CPU count {}; supported 1..={}",
        topology.count,
        MAX_CPUS
    );
    assert_eq!(topology.flags & 1, 0, "x2APIC is not supported");
    let mut next = 1;
    for i in 0..topology.count as usize {
        let id = unsafe { (**topology.cpus.add(i)).lapic_id };
        assert!(id <= 255, "unsupported xAPIC ID {}", id);
        assert!(
            !IDS.iter().any(|entry| entry.load(Relaxed) == id),
            "duplicate LAPIC ID"
        );
        let logical = if id == topology.bsp_lapic_id {
            0
        } else {
            let logical = next;
            next += 1;
            logical
        };
        assert!(logical < MAX_CPUS, "missing BSP in CPU topology");
        IDS[logical].store(id, Relaxed);
    }
    assert_ne!(IDS[0].load(Relaxed), u32::MAX, "missing BSP");
    COUNT.store(topology.count as usize, Release);
    let features = unsafe { __cpuid(1) };
    assert_ne!(features.edx & (1 << 9), 0, "local APIC required");
    let base: u64;
    unsafe {
        let (low, high): (u32, u32);
        asm!("rdmsr", in("ecx") 0x1bu32, out("eax") low, out("edx") high);
        base = ((u64::from(high) << 32) | u64::from(low)) & 0xffff_f000;
        LAPIC = crate::memory::map_device(base).cast();
    }
    local_init();
    // One PIT2 reference calibrates all equal-frequency LAPIC timers.
    unsafe {
        write(0x3e0, 3); // divide by 16
        write(0x320, 1 << 16);
        write(0x380, u32::MAX);
    }
    let start = crate::clock::micros();
    while crate::clock::micros() - start < 10_000 {
        core::hint::spin_loop();
    }
    unsafe {
        TIMER_COUNT = u32::MAX - read(0x390);
        assert!(TIMER_COUNT > 100, "LAPIC timer calibration failed");
    }
    ONLINE[0].store(true, Release);
    GATE_START_US[0].store(crate::clock::micros(), Relaxed);
    GATE_ACQUISITIONS[0].store(1, Relaxed);
    crate::log!(
        "smp: {} CPUs, xAPIC, 100 Hz local preemption, max={}\n",
        count(),
        MAX_CPUS
    );
}

fn local_init() {
    unsafe {
        let (low, high): (u32, u32);
        asm!("rdmsr", in("ecx") 0x1bu32, out("eax") low, out("edx") high);
        assert_eq!(low & (1 << 10), 0, "unexpected x2APIC mode");
        asm!("wrmsr", in("ecx") 0x1bu32, in("eax") low | (1 << 11), in("edx") high);
        write(0x80, 0);
        write(0x350, 1 << 16);
        write(0x360, 1 << 16);
        write(0x370, 1 << 16);
        write(0xf0, 0x100 | 255);
    }
}

pub fn timer_init() {
    unsafe {
        write(0x3e0, 3);
        write(0x320, (1 << 17) | 32);
        write(0x380, TIMER_COUNT);
    }
}

pub fn ack(vector: u64) {
    let index = cpu();
    match vector {
        32 => {
            TIMERS[index].fetch_add(1, Relaxed);
        }
        33 => {
            IPIS[index].fetch_add(1, Relaxed);
        }
        _ => return,
    }
    unsafe { write(0xb0, 0) };
}

fn ipi(index: usize) {
    unsafe {
        while read(0x300) & (1 << 12) != 0 {
            core::hint::spin_loop();
        }
        write(0x310, IDS[index].load(Relaxed) << 24);
        write(0x300, 33);
    }
}

pub fn wake_idle() {
    for index in 0..count() {
        if index != cpu() && ONLINE[index].load(Acquire) && IDLE[index].load(Acquire) {
            ipi(index);
        }
    }
}

// Called before touching shared Rust state. Waiters use only atomics and the
// immutable kernel root, so a gate holder can quiesce them without deadlock.
pub fn lock() {
    let index = cpu();
    let start = crate::clock::micros();
    ENTRY_US[index].store(start, Relaxed);
    crate::memory::activate_kernel();
    PARKED[index].store(true, Release);
    let ticket = NEXT_TICKET.fetch_add(1, Relaxed);
    while SERVING.load(Acquire) != ticket {
        if FATAL.load(Acquire) {
            nmi_stop();
        }
        core::hint::spin_loop();
    }
    if FATAL.load(Acquire) {
        nmi_stop();
    }
    OWNER.store(index, Relaxed);
    let now = crate::clock::micros();
    let waited = now.saturating_sub(start);
    GATE_ACQUISITIONS[index].fetch_add(1, Relaxed);
    GATE_WAIT_US[index].fetch_add(waited, Relaxed);
    GATE_WAIT_MAX_US[index].fetch_max(waited, Relaxed);
    GATE_START_US[index].store(now, Relaxed);
}

fn unlock(index: usize) {
    let elapsed = crate::clock::micros().saturating_sub(GATE_START_US[index].load(Relaxed));
    GATE_HOLD_US[index].fetch_add(elapsed, Relaxed);
    GATE_HOLD_MAX_US[index].fetch_max(elapsed, Relaxed);
    OWNER.store(MAX_CPUS, Relaxed);
    SERVING.fetch_add(1, Release);
}

pub fn assert_gate() {
    assert_eq!(OWNER.load(Relaxed), cpu(), "shared state without kernel gate");
}

pub fn scheduling_info(index: usize) -> minik_abi::SchedulerInfo {
    let now = crate::clock::micros();
    let live = if OWNER.load(Relaxed) == index {
        now.saturating_sub(GATE_START_US[index].load(Relaxed))
    } else {
        0
    };
    minik_abi::SchedulerInfo {
        logical_id: index as u64,
        sample_us: now,
        gate_acquisitions: GATE_ACQUISITIONS[index].load(Relaxed),
        gate_wait_us: GATE_WAIT_US[index].load(Relaxed),
        gate_wait_max_us: GATE_WAIT_MAX_US[index].load(Relaxed),
        gate_hold_us: GATE_HOLD_US[index].load(Relaxed).saturating_add(live),
        gate_hold_max_us: GATE_HOLD_MAX_US[index].load(Relaxed).max(live),
        ..Default::default()
    }
}

pub fn entry_us(index: usize) -> u64 {
    ENTRY_US[index].load(Acquire)
}

// No shared subsystem references may remain live after this operation.
pub fn idle(delay_ms: u64) {
    let index = cpu();
    check_stack(index);
    let shorten = delay_ms < 10;
    if shorten {
        unsafe { write(0x380, (TIMER_COUNT / 10 * delay_ms.max(1) as u32).max(1)) };
    }
    assert_eq!(OWNER.load(Relaxed), index, "idle without kernel gate");
    IDLE[index].store(true, Release);
    unlock(index);
    crate::arch::idle();
    if shorten {
        unsafe { write(0x380, TIMER_COUNT) };
    }
    IDLE[index].store(false, Release);
    lock();
}

pub fn quiesce() {
    let me = cpu();
    assert_eq!(OWNER.load(Relaxed), me, "rendezvous without kernel gate");
    for index in 0..count() {
        if index != me && ONLINE[index].load(Acquire) && !PARKED[index].load(Acquire) {
            ipi(index);
        }
    }
    let deadline = crate::clock::micros() + 2_000_000;
    for index in 0..count() {
        if index != me {
            while ONLINE[index].load(Acquire) && !PARKED[index].load(Acquire) {
                assert!(
                    crate::clock::micros() < deadline,
                    "CPU {} failed to quiesce",
                    index
                );
                core::hint::spin_loop();
            }
        }
    }
}

pub fn stop_others() {
    if !FATAL.swap(true, AcqRel) {
        unsafe {
            if !LAPIC.is_null() {
                let me = __cpuid(1).ebx >> 24;
                for index in 0..count() {
                    if ONLINE[index].load(Acquire) && IDS[index].load(Relaxed) != me {
                        while read(0x300) & (1 << 12) != 0 {
                            core::hint::spin_loop();
                        }
                        write(0x310, IDS[index].load(Relaxed) << 24);
                        // NMI has an independent, assembly-only halt path.
                        write(0x300, 4 << 8);
                    }
                }
                for index in 0..count() {
                    if ONLINE[index].load(Acquire) && IDS[index].load(Relaxed) != me {
                        while !STOPPED[index].load(Acquire) {
                            core::hint::spin_loop();
                        }
                    }
                }
            }
        }
    }
}

#[no_mangle]
extern "C" fn nmi_stop() -> ! {
    STOPPED[cpu()].store(true, Release);
    crate::arch::stop_local()
}

pub fn info(index: usize) -> minik_abi::CpuInfo {
    minik_abi::CpuInfo {
        logical_id: index as u64,
        lapic_id: IDS[index].load(Relaxed) as u64,
        online: u64::from(ONLINE[index].load(Acquire)),
        entries: ENTRIES[index].load(Relaxed),
        timers: TIMERS[index].load(Relaxed),
        ipis: IPIS[index].load(Relaxed),
        dispatches: DISPATCHES[index].load(Relaxed),
    }
}

fn frame_address() -> *mut Frame {
    unsafe { (STACKS[cpu()] - core::mem::size_of::<Frame>() as u64) as *mut Frame }
}

#[no_mangle]
extern "C" fn trap_stack(frame: *const Frame) -> *mut Frame {
    crate::fpu::capture();
    let target = frame_address();
    unsafe { ptr::copy(frame, target, 1) };
    ENTRIES[cpu()].fetch_add(1, Relaxed);
    target
}

#[no_mangle]
#[cfg_attr(feature = "guard-fault", allow(unreachable_code))]
extern "C" fn leave_kernel(frame: *const Frame) -> *mut Frame {
    let target = frame_address();
    unsafe { ptr::copy(frame, target, 1) };
    let index = cpu();
    #[cfg(feature = "guard-fault")]
    {
        crate::log!(
            "guard-test: expected fatal dispatch-stack underflow cpu={}\n",
            index
        );
        unsafe {
            asm!("mov rsp, {}; push rax; ud2", in(reg) STACKS[index] - STACK_SIZE as u64, options(noreturn));
        }
    }
    check_stack(index);
    assert_eq!(
        OWNER.load(Relaxed),
        index,
        "user return without kernel gate"
    );
    DISPATCHES[index].fetch_add(1, Relaxed);
    crate::process::user_dispatch();
    crate::process::restore_fpu();
    // IF remains clear through iretq. A pending rendezvous interrupts the
    // selected user context before any of its frames can be reclaimed.
    PARKED[index].store(false, Release);
    unlock(index);
    target
}

extern "C" fn ap_start(_: *mut crate::boot::Cpu) -> ! {
    unsafe { asm!("cli", options(nomem, nostack)) };
    assert!(BOOT_READY.load(Acquire), "AP before BSP publication");
    crate::memory::activate_kernel();
    crate::arch::init();
    local_init();
    timer_init();
    ONLINE[cpu()].store(true, Release);
    lock();
    crate::log!(
        "smp: CPU {} LAPIC {} online\n",
        cpu(),
        IDS[cpu()].load(Relaxed)
    );
    crate::process::secondary_start()
}

pub fn start_aps() {
    let topology = crate::boot::multiprocessors();
    BOOT_READY.store(true, Release);
    for index in 0..topology.count as usize {
        let info = unsafe { &*(*topology.cpus.add(index)) };
        if info.lapic_id != topology.bsp_lapic_id {
            info.goto_address.store(ap_start as usize as u64, Release);
        }
    }
    let deadline = crate::clock::micros() + 2_000_000;
    for (index, online) in ONLINE.iter().enumerate().take(count()) {
        while !online.load(Acquire) {
            assert!(
                crate::clock::micros() < deadline,
                "CPU {} failed to start",
                index
            );
            core::hint::spin_loop();
        }
    }
}
