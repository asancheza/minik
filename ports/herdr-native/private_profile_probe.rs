#![no_main]
#![feature(minik_process, alloc_error_hook)]

#[path = "native.rs"]
#[allow(dead_code)]
mod native;

use minik_abi as abi;
use std::alloc::{GlobalAlloc, Layout, System};
use std::io::{BufRead, Read, Write};
use std::process::Command;

fn allocator_resize(announce: bool) {
    unsafe extern "C" {
        fn minik_alloc_heap_pages() -> usize;
    }
    for alignment in [1, 2, 4, 8, 16, 16_384] {
        let original = Layout::from_size_align(65_536, alignment).unwrap();
        unsafe {
            let pointer = System.alloc(original);
            assert!(!pointer.is_null());
            pointer.write_bytes(0x6b, original.size());
            let pages = minik_alloc_heap_pages();
            let smaller = System.realloc(pointer, original, 32_768);
            assert_eq!(smaller, pointer, "native shrink must not duplicate the allocation");
            assert_eq!(minik_alloc_heap_pages(), pages);
            let smaller_layout = Layout::from_size_align(32_768, alignment).unwrap();
            let larger = System.realloc(smaller, smaller_layout, 98_304);
            assert!(!larger.is_null());
            assert_eq!(larger as usize % alignment, 0);
            assert!(std::slice::from_raw_parts(larger, 32_768).iter().all(|byte| *byte == 0x6b));
            System.dealloc(larger, Layout::from_size_align(98_304, alignment).unwrap());
        }
    }
    if announce {
        println!("MINIK_NATIVE_REALLOC_PASS inplace_shrink aligned_grow preserved_contents");
    }
}

fn allocator_lowered_quota() {
    let layout = Layout::from_size_align(17, 8).unwrap();
    unsafe {
        let pointer = System.alloc(layout);
        assert!(!pointer.is_null());
        pointer.write_bytes(0x6b, layout.size());
        native::call(abi::VM_LIMIT, 2048, 0, 0).unwrap();
        assert_eq!(native::call(abi::VM_GET_LIMIT, 0, 0, 0).unwrap(), 2048);
        let resized = System.realloc(pointer, layout, 41);
        assert!(!resized.is_null());
        assert_eq!(resized as usize % 8, 0);
        assert!(std::slice::from_raw_parts(resized, 17).iter().all(|byte| *byte == 0x6b));
        System.dealloc(resized, Layout::from_size_align(41, 8).unwrap());
    }
}

fn allocator_tail_growth() {
    unsafe extern "C" {
        fn minik_alloc_heap_pages() -> usize;
    }
    unsafe {
        let pages = minik_alloc_heap_pages();
        assert!(pages < 508);
        let layout = Layout::from_size_align((508 - pages) * 4096 - 128, 8).unwrap();
        let fill = System.alloc(layout);
        assert!(!fill.is_null());
        fill.write_bytes(0x6b, layout.size());
        assert_eq!(minik_alloc_heap_pages(), 508);
        let tail_layout = Layout::from_size_align(16_384, 8).unwrap();
        let tail = System.alloc(tail_layout);
        assert!(!tail.is_null(), "the four remaining pages must extend the free contiguous tail");
        tail.write_bytes(0x7c, tail_layout.size());
        assert_eq!(minik_alloc_heap_pages(), 512);
        let before = owned_frames();
        assert!(System.alloc(Layout::from_size_align(4096, 8).unwrap()).is_null());
        assert_eq!(owned_frames(), before);
        native::call(abi::VM_LIMIT, 2048, 0, 0).unwrap();
        assert!(System.alloc(Layout::from_size_align(4096, 8).unwrap()).is_null());
        assert_eq!(owned_frames(), before);
        assert!(std::slice::from_raw_parts(fill, layout.size()).iter().all(|byte| *byte == 0x6b));
        assert!(std::slice::from_raw_parts(tail, tail_layout.size()).iter().all(|byte| *byte == 0x7c));
        System.dealloc(tail, tail_layout);
        System.dealloc(fill, layout);
    }
}

fn allocator_legacy_limit() {
    unsafe extern "C" {
        fn minik_alloc_heap_pages() -> usize;
    }
    assert!(matches!(native::call(abi::VM_GET_LIMIT, 0, 0, 0).unwrap(), 512 | 2048));
    unsafe {
        let pages = minik_alloc_heap_pages();
        let layout = Layout::from_size_align((380 - pages) * 4096 - 128, 8).unwrap();
        let fill = System.alloc(layout);
        assert!(!fill.is_null());
        fill.write_bytes(0x6b, layout.size());
        assert_eq!(minik_alloc_heap_pages(), 380);
        let before = owned_frames();
        assert!(System.alloc(Layout::from_size_align(16_384, 8).unwrap()).is_null());
        assert_eq!(owned_frames(), before);
        assert!(std::slice::from_raw_parts(fill, layout.size()).iter().all(|byte| *byte == 0x6b));
        System.dealloc(fill, layout);
    }
}

fn owned_frames() -> u64 {
    let mut memory = abi::RuntimeMemoryInfo::default();
    native::call(
        abi::RUNTIME_MEMORY_INFO,
        (&raw mut memory) as u64,
        0,
        0,
    )
    .unwrap();
    memory.process_owned_frames
}

fn allocator_exhaustion() {
    unsafe extern "C" {
        fn minik_alloc_heap_pages() -> usize;
    }
    assert!(owned_frames() < 512, "virtual arena must not commit its full capacity up front");
    let sizes = [160_000, 320_000, 160_000, 320_000, 320_000];
    let mut pointers = [std::ptr::null_mut(); 5];
    unsafe {
        for (index, size) in sizes.into_iter().enumerate() {
            pointers[index] = System.alloc(Layout::from_size_align(size, 16_384).unwrap());
            assert!(!pointers[index].is_null());
            pointers[index].write_bytes(0x6b, size);
        }
        assert!(minik_alloc_heap_pages() <= 512);
        let before = owned_frames();
        assert!(before <= 4096);
        let failed = System.realloc(
            pointers[0],
            Layout::from_size_align(sizes[0], 16_384).unwrap(),
            1_280_000,
        );
        assert!(failed.is_null());
        assert_eq!(owned_frames(), before, "failed growth must not add mappings");
        assert_eq!(pointers[0] as usize % 16_384, 0);
        assert!(std::slice::from_raw_parts(pointers[0], sizes[0]).iter().all(|byte| *byte == 0x6b));
        for index in 0..2 {
            System.dealloc(pointers[index], Layout::from_size_align(sizes[index], 16_384).unwrap());
        }
        let pages = minik_alloc_heap_pages();
        for size in [450_000, 320_000] {
            let layout = Layout::from_size_align(size, 16_384).unwrap();
            let merged = System.alloc(layout);
            assert!(!merged.is_null(), "small/large freed blocks must coalesce");
            assert_eq!(merged as usize % 16_384, 0);
            assert_eq!(minik_alloc_heap_pages(), pages);
            merged.write_bytes(0x7c, size);
            System.dealloc(merged, layout);
        }
        for index in 2..5 {
            System.dealloc(pointers[index], Layout::from_size_align(sizes[index], 16_384).unwrap());
        }
    }
}

fn child(private: bool) {
    if private {
        allocator_resize(false);
        allocator_exhaustion();
    }
    assert_eq!(
        native::call(abi::VM_GET_LIMIT, 0, 0, 0).unwrap(),
        if private { 4096 } else { 512 }
    );
    assert_eq!(std::env::var("PRIVATE_CONTEXT").unwrap(), "explicit");
    assert_eq!(std::env::current_dir().unwrap().to_str().unwrap(), "/tmp");
    let mut session = abi::SessionInfo::default();
    let pid = std::process::id();
    native::call(
        abi::PROCESS_SESSION,
        1,
        pid.into(),
        (&raw mut session) as u64,
    )
    .unwrap();
    assert_eq!(
        session.session == u64::from(pid),
        std::env::var("SESSION_LEADER").unwrap() == "1"
    );
    if private {
        let mut descendant = Command::new(std::env::current_exe().unwrap());
        let output = descendant
            .arg("ordinary")
            .env_clear()
            .env("PRIVATE_CONTEXT", "explicit")
            .env("SESSION_LEADER", "0")
            .current_dir("/tmp")
            .output()
            .unwrap();
        assert!(output.status.success(), "ordinary descendant: {:?}", output);
        assert_eq!(output.stdout, b"PRIVATE_CHILD_CONTEXT_PASS\n");
    }
    println!("PRIVATE_CHILD_CONTEXT_PASS");
}

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("private") => return child(true),
        Some("ordinary") => return child(false),
        Some("allocator-quota-change") => return allocator_lowered_quota(),
        Some("allocator-tail") => return allocator_tail_growth(),
        Some("allocator-legacy") => return allocator_legacy_limit(),
        Some("allocator-fatal") => {
            std::alloc::set_alloc_error_hook(|layout| {
                unsafe extern "C" {
                    fn minik_alloc_report_failure(size: usize, alignment: usize) -> !;
                }
                unsafe { minik_alloc_report_failure(layout.size(), layout.align()) };
            });
            std::hint::black_box(Vec::<u8>::with_capacity(2 * 1024 * 1024));
            panic!("allocation above the private C payload ceiling succeeded");
        }
        Some("waiting") => {
            println!("WAIT_READY");
            let mut input = [0];
            std::io::stdin().read_exact(&mut input).unwrap();
            assert_eq!(input, *b"X");
            std::process::exit(7);
        }
        _ => {}
    }
    allocator_resize(true);
    for case in ["allocator-quota-change", "allocator-tail"] {
        assert!(Command::new(std::env::current_exe().unwrap())
            .arg(case)
            .private_native(true)
            .spawn().unwrap().wait().unwrap().success());
    }
    for large in [false, true] {
        assert!(Command::new(std::env::current_exe().unwrap())
            .arg("allocator-legacy")
            .large_native(large)
            .spawn().unwrap().wait().unwrap().success());
    }
    println!("MINIK_PRIVATE_HEAP512_PASS real4096 cap512 legacy384 tail508_to512 lowered_quota failure_atomic");
    let mut log = std::fs::File::create("/tmp/minik-oom-log").unwrap();
    log.write_all(&[b'X'; abi::FILE_CAPACITY]).unwrap();
    let fatal = Command::new(std::env::current_exe().unwrap())
        .arg("allocator-fatal")
        .private_native(true)
        .stderr(std::process::Stdio::from(log))
        .output().unwrap();
    assert_eq!(fatal.status.code(), Some(127));
    let log = std::fs::read_to_string("/tmp/minik-oom-log").unwrap();
    let fallback = String::from_utf8_lossy(&fatal.stdout);
    assert_eq!(log.len(), abi::FILE_CAPACITY);
    assert!(fallback.contains("stderr write failed") &&
            fallback.contains("memory allocation of 2097152 bytes"));
    std::fs::remove_file("/tmp/minik-oom-log").unwrap();
    println!("MINIK_PRIVATE_OOM_REPORT_PASS no_stdio_allocation full_log normal127");
    let baseline = native::call(abi::FD_COUNT, 0, 0, 0).unwrap();
    for kill in [false, true] {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .arg("waiting")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let mut line = String::new();
        std::io::BufReader::new(child.stdout.as_mut().unwrap())
            .read_line(&mut line)
            .unwrap();
        assert_eq!(line, "WAIT_READY\n");
        assert!(child.try_wait().unwrap().is_none());
        if kill {
            child.kill().unwrap();
        } else {
            child.stdin.as_mut().unwrap().write_all(b"X").unwrap();
        }
        let status = child.wait().unwrap();
        if kill {
            assert_eq!(status.native_signal(), Some(abi::SIGNAL_KILL as i32));
        } else {
            assert_eq!(status.code(), Some(7));
        }
        assert_eq!(child.try_wait().unwrap(), Some(status));
        assert_eq!(child.try_wait().unwrap(), Some(status));
    }
    for (case, private) in [
        (0, true),
        (1, true),
        (2, false),
        (3, true),
        (4, false),
        (5, true),
    ] {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .arg(if private { "private" } else { "ordinary" })
            .env_clear()
            .env("PRIVATE_CONTEXT", "explicit")
            .env("SESSION_LEADER", if case == 5 { "0" } else { "1" })
            .current_dir("/tmp");
        match case {
            0 => command.private_native(true).new_session(true),
            1 => command.new_session(true).private_native(true),
            2 => command
                .new_session(true)
                .private_native(true)
                .private_native(false),
            3 => command
                .private_native(true)
                .new_session(true)
                .new_session(false)
                .new_session(true),
            4 => command.new_session(true),
            _ => command
                .new_session(true)
                .private_native(true)
                .new_session(false),
        };
        let output = command.output().unwrap();
        assert!(output.status.success(), "private context case {case}: {:?}", output);
        assert!(output.stderr.is_empty());
        assert_eq!(output.stdout, b"PRIVATE_CHILD_CONTEXT_PASS\n");
    }
    for session in [false, true] {
        let error = Command::new(std::env::current_exe().unwrap())
            .large_native(true)
            .private_native(true)
            .new_session(session)
            .spawn()
            .unwrap_err();
        assert_eq!(error.raw_os_error(), Some(abi::INVALID as i32));
    }
    assert_eq!(native::call(abi::FD_COUNT, 0, 0, 0).unwrap(), baseline);
    println!("MINIK_PRIVATE_PROFILE_PASS explicit_context setters noinherit conflicting_profiles real_quota");
}

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    main();
    std::process::exit(0)
}
