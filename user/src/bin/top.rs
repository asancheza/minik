#![no_std]
#![no_main]
use minik_user::{self as os, runtime};
os::entry!(main);

fn main() -> i32 {
    os::println!("Cumulative boundary intervals, not calibrated utilization or device latency.");
    let memory = os::require(runtime::memory_info(), "top: memory");
    os::println!(
        "frames total={} free={} process-owned={} (includes page tables)",
        memory.total_frames,
        memory.free_frames,
        memory.process_owned_frames
    );
    for index in 0..4 {
        if let Some(cpu) = os::require(runtime::cpu_info(index), "top: cpu") {
            os::println!(
                "cpu={} user-us={} attributed-kernel-us={} sample-us={}",
                cpu.logical_id,
                cpu.user_us,
                cpu.kernel_us,
                cpu.sample_us
            );
        }
    }
    os::println!("PID user-us kernel-us frames wait-us io-count io-total-us io-max-us name");
    for index in 0..16 {
        if let Some(p) = os::require(runtime::process_info(index), "top: process") {
            let end = p.name.iter().position(|&b| b == 0).unwrap_or(p.name.len());
            os::println!(
                "{} {} {} {} {} {} {} {} {}",
                p.pid,
                p.user_us,
                p.kernel_us,
                p.owned_frames,
                p.io_wait_us,
                p.io_completed,
                p.io_latency_us,
                p.io_max_us,
                core::str::from_utf8(&p.name[..end]).unwrap_or("?")
            );
        }
    }
    0
}
