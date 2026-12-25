use super::check;
use core::fmt::Write;
use minik_user::{self as os, control as ctl};

fn get<T>(value: os::Result<T>) -> T {
    os::require(value, "probe: benchmark")
}

fn millis() -> u64 {
    unsafe { os::raw_syscall(os::MONOTONIC_MS, 0, 0, 0, 0) as u64 }
}

fn resources() -> (u64, u64, u64, u64) {
    let group = get(ctl::group_info(0));
    (
        get(os::memory_info()).free_pages,
        group.pages,
        group.tasks,
        group.processes,
    )
}

fn hash(mut value: u64, bytes: &[u8]) -> u64 {
    for &byte in bytes {
        value = (value ^ u64::from(byte)).wrapping_mul(0x100000001b3);
    }
    value
}

fn create(length: usize) {
    let fd = get(os::open(
        "/data/bench",
        os::OPEN_CREATE | os::OPEN_TRUNCATE | os::OPEN_WRITE,
    ));
    let mut buffer = [0; 4096];
    for (i, b) in buffer.iter_mut().enumerate() {
        *b = (i % 251) as u8;
    }
    for _ in 0..length / buffer.len() {
        get(os::write_all(fd, &buffer));
    }
    get(os::close(fd));
}

fn read_all(length: usize) -> u64 {
    let fd = get(os::open("/data/bench", os::OPEN_READ));
    let mut buffer = [0; 4096];
    let mut checksum = 0xcbf29ce484222325;
    for _ in 0..length / buffer.len() {
        check(
            get(os::read(fd, &mut buffer)) == buffer.len(),
            "benchmark short read",
        );
        check(
            buffer
                .iter()
                .enumerate()
                .all(|(i, &b)| b == (i % 251) as u8),
            "benchmark exact data",
        );
        checksum = hash(checksum, &buffer);
    }
    check(get(os::read(fd, &mut buffer)) == 0, "benchmark EOF");
    get(os::close(fd));
    checksum
}

fn cache_check() {
    for pointer in [u64::MAX, 0x400000] {
        check(
            unsafe { os::raw_syscall(os::BLOCK_CACHE_INFO, pointer, 0, 0, 0) } == os::INVALID,
            "cache diagnostics pointer protection",
        );
    }
    let baseline = resources();
    create(4096);
    let before = get(os::block_cache_info());
    let expected = read_all(4096);
    check(read_all(4096) == expected, "cache checksum");
    let after = get(os::block_cache_info());
    if after.enabled != 0 {
        check(
            after.hits > before.hits && after.misses > before.misses,
            "cache hits and misses",
        );
    }
    let fd = get(os::open("/data/bench", os::OPEN_READ | os::OPEN_WRITE));
    get(os::seek(fd, 513, 0));
    get(os::write_all(fd, b"changed"));
    get(os::seek(fd, 510, 0));
    let mut bytes = [0; 13];
    check(
        get(os::read(fd, &mut bytes)) == 13 && &bytes[3..10] == b"changed",
        "cache partial overlap",
    );
    get(os::close(fd));
    check(
        get(os::block_cache_info()).invalidations > after.invalidations || after.enabled == 0,
        "overlap invalidation",
    );
    get(ctl::chmod("/data/bench", 0o600));
    check(
        get(os::wait(get(os::spawn(
            "control run 1001 77 0 probe bench-denied",
        )))) == 0,
        "cache DAC",
    );
    let before = get(os::block_cache_info());
    create(128 * 1024);
    read_all(128 * 1024);
    if before.enabled != 0 {
        check(
            get(os::block_cache_info()).evictions > before.evictions,
            "cache eviction",
        );
    }
    get(os::rename("/data/bench", "/data/bench-renamed"));
    let fd = get(os::open("/data/bench-renamed", os::OPEN_READ));
    let mut byte = [0];
    check(
        get(os::read(fd, &mut byte)) == 1 && byte[0] == 0,
        "cache rename bytes",
    );
    get(os::close(fd));
    get(os::unlink("/data/bench-renamed"));
    check(resources() == baseline, "benchmark exact resources");
    os::println!("probe: bounded cache hits/misses, eviction, partial overlap, DAC and cleanup OK");
}

fn cpu_worker() -> i32 {
    let mut value = 0xcbf29ce484222325u64;
    for i in 0..8_000_000u64 {
        value = (core::hint::black_box(value) ^ (i & 255)).wrapping_mul(0x100000001b3);
    }
    // Host harness independently computes this deterministic recurrence.
    let mut line = os::buffer::Buffer::<64>::default();
    writeln!(&mut line, "BENCH_CPU_CHECKSUM {}", value).expect("benchmark checksum line");
    get(os::write(line.bytes()));
    0
}

pub fn run(args: &str) -> i32 {
    let mut args = args.split_whitespace().skip(1);
    match args.next() {
        Some("bench-check") => cache_check(),
        Some("bench-denied") => {
            check(
                os::open("/data/bench", os::OPEN_READ) == Err(os::PERMISSION),
                "warm cache DAC denied",
            );
            check(
                matches!(os::block_cache_info(), Err(os::PERMISSION)),
                "cache diagnostics admin denied",
            );
        }
        Some("bench-worker") => return cpu_worker(),
        Some("bench-info") => {
            let info = get(os::block_cache_info());
            os::println!(
                "BENCH_CACHE {} {} {} {}",
                info.enabled,
                info.capacity_bytes,
                info.resident_bytes,
                info.entries
            );
            os::println!(
                "BENCH_DEVICE {} {} {}",
                info.device_reads,
                info.device_writes,
                info.device_flushes
            );
        }
        Some(mode @ ("bench-cpu" | "bench-hot" | "bench-scan")) => {
            let workers: usize = args.next().and_then(|v| v.parse().ok()).unwrap_or(1);
            check((1..=4).contains(&workers), "benchmark workers");
            let length = if mode == "bench-hot" {
                16 * 1024
            } else {
                128 * 1024
            };
            if mode != "bench-cpu" {
                create(length);
            }
            let baseline = resources();
            if mode != "bench-cpu" {
                read_all(length);
            }
            for sample in 0..7 {
                let before = get(os::block_cache_info());
                let started = millis();
                let mut checksum = 0;
                let bytes;
                if mode == "bench-cpu" {
                    let mut pids = [0; 4];
                    for pid in &mut pids[..workers] {
                        *pid = get(os::spawn("probe bench-worker"));
                    }
                    for pid in &pids[..workers] {
                        check(get(os::wait(*pid)) == 0, "benchmark worker status");
                    }
                    bytes = 0;
                } else {
                    for _ in 0..4 {
                        let value = core::hint::black_box(read_all(length));
                        check(
                            checksum == 0 || checksum == value,
                            "benchmark repeat checksum",
                        );
                        checksum = value;
                    }
                    bytes = length * 4;
                }
                let elapsed = millis() - started;
                let after = get(os::block_cache_info());
                check(resources() == baseline, "benchmark sample resource cleanup");
                os::println!(
                    "BENCH {} {} {} {} {} {} {} {} {} {} {} {}",
                    mode,
                    sample,
                    workers,
                    elapsed,
                    bytes,
                    checksum,
                    after.hits - before.hits,
                    after.misses - before.misses,
                    after.device_reads - before.device_reads,
                    after.device_writes - before.device_writes,
                    after.device_flushes - before.device_flushes,
                    get(os::memory_info()).free_pages
                );
            }
            let info = get(os::block_cache_info());
            os::println!(
                "BENCH_CACHE {} {} {} {}",
                info.enabled,
                info.capacity_bytes,
                info.resident_bytes,
                info.entries
            );
            if mode != "bench-cpu" {
                get(os::unlink("/data/bench"));
            }
        }
        _ => return 2,
    }
    0
}
