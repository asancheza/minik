use super::check;
use minik_user::{self as os, control as ctl};

fn get<T>(value: os::Result<T>) -> T {
    os::require(value, "probe: disk")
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

fn pattern(offset: usize) -> u8 {
    ((offset.wrapping_mul(37) + offset / 251) % 256) as u8
}

fn exact(write: bool) {
    check(
        unsafe { os::raw_syscall(os::FILE_LIMIT, u64::MAX, 1, 0, 0) } == os::INVALID,
        "capacity pointer bounds",
    );
    check(
        os::file_limit("/data/../large") == Err(os::INVALID),
        "capacity path validation",
    );
    check(
        get(os::file_limit("/data/not-created")) == 2 * 1024 * 1024,
        "missing leaf backend capacity",
    );
    check(
        os::file_limit("/data/no-parent/leaf") == Err(os::NOT_FOUND),
        "capacity missing parent",
    );
    let fd = get(os::open(
        "/data/large",
        if write {
            os::OPEN_CREATE | os::OPEN_TRUNCATE | os::OPEN_WRITE
        } else {
            os::OPEN_READ
        },
    ));
    let mut buffer = [0; 4096];
    let length = 5 * buffer.len() + 17;
    for offset in (0..length).step_by(buffer.len()) {
        let count = buffer.len().min(length - offset);
        for (i, byte) in buffer[..count].iter_mut().enumerate() {
            *byte = pattern(offset + i);
        }
        if write {
            get(os::write_all(fd, &buffer[..count]));
        } else {
            buffer.fill(0);
            check(
                get(os::read(fd, &mut buffer[..count])) == count,
                "large read count",
            );
            check(
                buffer[..count]
                    .iter()
                    .enumerate()
                    .all(|(i, b)| *b == pattern(offset + i)),
                "large file exact bytes",
            );
        }
    }
    get(os::close(fd));
    if !write {
        return;
    }
    let fd = get(os::open(
        "/data/edge",
        os::OPEN_CREATE | os::OPEN_TRUNCATE | os::OPEN_READ | os::OPEN_WRITE,
    ));
    let capacity = get(os::file_limit("/data/edge"));
    check(capacity == 2 * 1024 * 1024, "backend capacity");
    check(
        get(os::seek(fd, capacity as i64, 0)) == capacity,
        "seek to capacity",
    );
    check(
        os::seek(fd, 1, 1) == Err(os::TOO_LARGE),
        "seek beyond capacity",
    );
    check(
        os::seek(fd, i64::MAX, 1) == Err(os::INVALID),
        "seek overflow",
    );
    check(os::seek(fd, -1, 0) == Err(os::INVALID), "negative seek");
    check(os::write_fd(fd, b"x") == Err(os::TOO_LARGE), "full extent");
    get(os::seek(fd, -3, 1));
    check(
        get(os::write_fd(fd, b"end!")) == 3,
        "partial capacity write",
    );
    get(os::seek(fd, -8, 2));
    check(
        get(os::read(fd, &mut buffer[..8])) == 8 && &buffer[..8] == b"\0\0\0\0\0end",
        "zero-filled hole",
    );
    check(get(os::read(fd, &mut buffer)) == 0, "EOF");
    get(os::seek(fd, 513, 0));
    get(os::write_all(fd, b"unaligned"));
    get(os::seek(fd, 510, 0));
    check(
        get(os::read(fd, &mut buffer[..12])) == 12 && &buffer[..12] == b"\0\0\0unaligned",
        "unaligned read/overwrite",
    );
    get(os::close(fd));
    let fd = get(os::open("/data/edge", os::OPEN_WRITE | os::OPEN_TRUNCATE));
    get(os::seek(fd, 2, 0));
    get(os::write_all(fd, b"!"));
    get(os::close(fd));
    let fd = get(os::open("/data/edge", os::OPEN_READ));
    check(
        get(os::read(fd, &mut buffer)) == 3 && &buffer[..3] == b"\0\0!",
        "truncate does not expose stale bytes",
    );
    get(os::close(fd));
}

fn lifecycle() {
    let baseline = resources();
    for _ in 0..6 {
        check(
            get(os::wait(get(os::spawn("/data/probe child")))) == 37,
            "disk exit status",
        );
        check(
            get(os::wait(get(os::spawn("/data/fault")))) == 134,
            "disk fault status",
        );
        check(
            get(os::wait(get(os::spawn("/data/nx")))) == 142,
            "disk data NX",
        );
        check(
            get(os::wait(get(os::spawn("/data/text")))) == 142,
            "disk text read-only",
        );
        check(
            resources() == baseline,
            "disk exact frame/task/process reclamation",
        );
    }
    for name in [
        "/data/truncated",
        "/data/overflow",
        "/data/wx",
        "/data/entry",
        "/data/dynamic",
        "/data/headers",
        "/data/overlap",
        "/data/address",
        "/data/align",
    ] {
        check(
            os::spawn(name) == Err(os::INVALID),
            "malformed disk ELF rejected",
        );
        check(resources() == baseline, "invalid ELF rollback");
    }
    let group = get(ctl::group_info(0));
    let handle = get(ctl::group_create(group.handle));
    get(ctl::group_attach(0, handle));
    let usage = get(ctl::group_info(handle));
    let before = resources();
    get(ctl::group_limit(
        handle,
        os::GroupLimits {
            pages: usage.pages + 1,
            tasks: 0,
            cpu_ms: 0,
        },
    ));
    check(
        os::spawn("/data/probe child") == Err(os::QUOTA),
        "disk page quota denial",
    );
    check(resources() == before, "disk page quota rollback");
    get(ctl::group_limit(
        handle,
        os::GroupLimits {
            pages: 0,
            tasks: usage.tasks,
            cpu_ms: 0,
        },
    ));
    check(
        os::spawn("/data/probe child") == Err(os::QUOTA),
        "disk task quota denial",
    );
    check(resources() == before, "disk task quota rollback");
    get(ctl::group_attach(0, group.handle));
    get(ctl::group_remove(handle));
    check(resources() == baseline, "disk quota group cleanup");

    let fd = get(os::open(
        "/data/inherited",
        os::OPEN_CREATE | os::OPEN_WRITE | os::OPEN_TRUNCATE,
    ));
    check(fd == 3, "inherited FD location");
    get(ctl::chmod("/data/inherited", 0));
    check(
        get(os::wait(get(os::spawn(
            "control run 1001 77 0 /data/probe disk-child",
        )))) == 0,
        "disk credentials and descriptor inheritance",
    );
    get(os::close(fd));
    get(ctl::chmod("/data/inherited", 0o644));
    check(
        resources() == baseline,
        "disk inherited description released",
    );
}

pub fn run(args: &str) -> i32 {
    match args.split_whitespace().nth(1) {
        Some("disk-write") => {
            exact(true);
            exact(false);
            os::println!(
                "probe: disk large exactness, capacity, holes, partial writes and seek bounds OK"
            );
        }
        Some("disk-read") => {
            exact(false);
            os::println!("probe: disk reboot exact bytes OK");
        }
        Some("disk-life") => {
            lifecycle();
            os::println!("probe: disk lifecycle, W^X/NX, invalid ELF, quotas and inheritance OK");
        }
        Some("disk-io") => {
            let baseline = resources();
            check(
                os::spawn("/data/c") == Err(os::DISK_IO),
                "disk ELF read error",
            );
            check(resources() == baseline, "disk ELF read error rollback");
            os::println!("probe: disk ELF I/O error rollback OK");
        }
        Some("disk-child") => {
            check(
                get(ctl::identity()) == os::Identity { uid: 1001, gid: 77 },
                "disk child identity",
            );
            get(os::write_all(3, b"inherited"));
            check(
                ctl::set_identity(0, 0) == Err(os::PERMISSION),
                "disk no privilege regain",
            );
        }
        _ => os::fail("probe: disk mode", os::INVALID),
    }
    0
}
