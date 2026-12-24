use core::fmt::Write;
use minik_user::{self as os, buffer::Buffer};

const PATH: &str = "/tmp/advisory-lock";

fn get<T>(value: os::Result<T>) -> T {
    os::require(value, "probe locks")
}
fn check(value: bool) {
    if !value {
        os::fail("probe locks: assertion", os::INVALID);
    }
}
fn independent() -> u64 {
    get(os::open(PATH, os::OPEN_READ))
}
fn lock(fd: u64) -> os::Result<()> {
    os::control::fd_lock(fd, os::LOCK_EXCLUSIVE)
}
fn unlock(fd: u64) {
    get(os::control::fd_lock(fd, os::LOCK_UNLOCK));
}

fn capacity() -> usize {
    let mut fds = [0; os::MAX_FDS];
    let mut count = 0;
    loop {
        match os::open(PATH, os::OPEN_READ) {
            Ok(fd) => {
                fds[count] = fd;
                count += 1;
            }
            Err(os::NO_FDS) => break,
            Err(error) => os::fail("probe locks: capacity", error),
        }
    }
    for &fd in &fds[..count] {
        get(os::close(fd));
    }
    count
}

pub fn run(args: &str) -> i32 {
    let mut words = args.split_whitespace().skip(1);
    match words.next() {
        Some("locks-conflict") => {
            let fd = independent();
            check(lock(fd) == Err(os::WOULD_BLOCK));
            get(os::close(fd));
            return 0;
        }
        Some("locks-fault") => {
            let fd = independent();
            get(lock(fd));
            unsafe {
                core::arch::asm!("ud2", options(noreturn));
            }
        }
        Some("locks-inherit") => {
            let fd: u64 = words.next().unwrap().parse().unwrap();
            let ready: u64 = words.next().unwrap().parse().unwrap();
            let release: u64 = words.next().unwrap().parse().unwrap();
            // Same description may relock idempotently; new opens still conflict.
            get(lock(fd));
            let other = independent();
            check(lock(other) == Err(os::WOULD_BLOCK));
            get(os::close(other));
            get(os::write_all(ready, b"r"));
            let mut byte = [0];
            check(get(os::read(release, &mut byte)) == 1);
            return 0;
        }
        _ => {}
    }
    match os::create(PATH, false) {
        Ok(()) | Err(os::EXISTS) => {}
        Err(error) => os::fail("probe locks: create", error),
    }
    let baseline = get(os::memory_info()).free_pages;
    let baseline_fds = capacity();
    check(os::control::fd_lock(u64::MAX, os::LOCK_EXCLUSIVE) == Err(os::BAD_FD));
    check(lock(0) == Err(os::INVALID));
    let pipe = get(os::pipe());
    check(lock(pipe[0]) == Err(os::INVALID));
    for fd in pipe {
        get(os::close(fd));
    }
    for _ in 0..4 {
        let first = independent();
        let second = independent();
        check(os::control::fd_lock(first, 9) == Err(os::INVALID));
        get(lock(first));
        get(lock(first));
        check(lock(second) == Err(os::WOULD_BLOCK));
        check(os::control::fd_lock(second, os::LOCK_UNLOCK) == Err(os::PERMISSION));
        let duplicate = get(os::dup2(first, 15));
        get(os::close(first));
        check(lock(second) == Err(os::WOULD_BLOCK));
        unlock(duplicate);
        get(lock(second));
        unlock(second);
        get(lock(duplicate));
        let child = get(os::spawn_io("probe locks-conflict", [0, 1, 2]));
        check(get(os::wait(child)) == 0);
        // Child retains a duplicate after parent's final reference closes.
        let ready = get(os::pipe());
        let release = get(os::pipe());
        let mut command = Buffer::<128>::default();
        write!(
            command,
            "probe locks-inherit {duplicate} {} {}",
            ready[1], release[0]
        )
        .unwrap();
        let child = get(os::spawn(command.text()));
        let mut byte = [0];
        check(get(os::read(ready[0], &mut byte)) == 1);
        get(os::close(duplicate));
        check(lock(second) == Err(os::WOULD_BLOCK));
        get(os::write_all(release[1], b"x"));
        check(get(os::wait(child)) == 0);
        get(lock(second));
        unlock(second);
        get(os::close(second));
        for fd in ready.into_iter().chain(release) {
            get(os::close(fd));
        }
        let child = get(os::spawn_io("probe locks-fault", [0, 1, 2]));
        check(get(os::wait(child)) == 134);
        let fd = independent();
        get(lock(fd));
        get(os::close(fd));
    }
    check(capacity() == baseline_fds);
    check(get(os::memory_info()).free_pages == baseline);
    os::println!("probe: advisory locks conflict/dup/inherit/final-close/exit/fault and exact FD/page reclamation OK");
    0
}
