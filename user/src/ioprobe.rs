use super::check;
use minik_user as os;

const PATH: &str = "/tmp/io-probe";

fn get<T>(value: os::Result<T>) -> T {
    os::require(value, "probe: descriptors")
}

fn pattern(bytes: &mut [u8], offset: usize) {
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = ((offset + index) % 251) as u8;
    }
}

pub fn run(args: &str) -> i32 {
    let mode = args.split_whitespace().nth(1).unwrap_or("");
    match mode {
        "io-inherit" => {
            let fd = args
                .split_whitespace()
                .nth(2)
                .unwrap()
                .parse::<u64>()
                .unwrap();
            let mut data = [0; 2];
            check(
                get(os::read(fd, &mut data)) == 2 && &data == b"cd",
                "inherited shared offset",
            );
            get(os::close(fd));
            return 37;
        }
        "io-produce" => {
            let mut data = [0; 4096];
            for offset in (0..40960).step_by(data.len()) {
                pattern(&mut data, offset);
                get(os::write_all(1, &data));
            }
            return 0;
        }
        "io-consume" => {
            let mut data = [0; 701];
            let mut offset = 0;
            loop {
                let len = get(os::read(0, &mut data));
                if len == 0 {
                    break;
                }
                for (i, &byte) in data[..len].iter().enumerate() {
                    check(byte == ((offset + i) % 251) as u8, "pipe bytes");
                }
                offset += len;
            }
            check(offset == 40960, "pipe complete length");
            return 37;
        }
        "io-read-fault" => {
            get(os::read(0, &mut [0]));
            unsafe {
                core::arch::asm!("ud2", options(noreturn));
            }
        }
        "io-leak-fault" => {
            for _ in 0..6 {
                get(os::pipe());
            }
            unsafe {
                core::arch::asm!("ud2", options(noreturn));
            }
        }
        "io-leak-exit" => {
            for _ in 0..6 {
                get(os::pipe());
            }
            return 0;
        }
        "io-hold" => {
            for _ in 0..6 {
                get(os::pipe());
            }
            get(os::write_all(1, b"R"));
            check(get(os::read(0, &mut [0])) == 0, "holding child control EOF");
            return 0;
        }
        _ => {}
    }

    check(os::close(u64::MAX) == Err(os::BAD_FD), "bad close");
    check(os::read(1, &mut [0]) == Err(os::BAD_FD), "write-only read");
    check(os::write_fd(0, b"x") == Err(os::BAD_FD), "read-only write");
    check(
        os::dup2(99, 1) == Err(os::BAD_FD),
        "invalid dup source preserves stdout",
    );
    let invalid_pipe = unsafe { os::raw_syscall(os::FD_PIPE, u64::MAX, 0, 0, 0) };
    check(invalid_pipe == os::INVALID, "pipe output preflight");
    let fd = get(os::open(
        PATH,
        os::OPEN_READ | os::OPEN_WRITE | os::OPEN_CREATE | os::OPEN_TRUNCATE,
    ));
    check(fd == 3, "lowest available descriptor");
    get(os::write_all(fd, b"abcdef"));
    get(os::seek(fd, 0, 0));
    let bad_read = unsafe { os::raw_syscall(os::FD_READ, fd, u64::MAX, 1, 0) };
    check(
        bad_read == os::INVALID && get(os::seek(fd, 0, 1)) == 0,
        "bad read preserves offset",
    );
    check(get(os::read(fd, &mut [0])) == 1, "initial file read");
    get(os::dup2(fd, 15));
    let mut byte = [0];
    check(
        get(os::read(15, &mut byte)) == 1 && byte[0] == b'b',
        "dup offset",
    );
    check(get(os::dup2(fd, fd)) == fd, "dup to self");
    let mut command = os::buffer::Buffer::<64>::default();
    use core::fmt::Write;
    write!(command, "probe io-inherit {}", fd).unwrap();
    let pid = get(os::spawn(core::str::from_utf8(command.bytes()).unwrap()));
    check(get(os::wait(pid)) == 37, "inherit child status");
    check(
        get(os::read(15, &mut byte)) == 1 && byte[0] == b'e',
        "child close preserves parent description",
    );
    get(os::close(15));
    get(os::close(fd));
    check(os::close(fd) == Err(os::BAD_FD), "double close");

    let fd = get(os::open(PATH, os::OPEN_WRITE | os::OPEN_APPEND));
    get(os::seek(fd, 0, 0));
    get(os::write_all(fd, b"g"));
    check(get(os::seek(fd, 0, 1)) == 7, "append ignores seek on write");
    get(os::close(fd));
    let fd = get(os::open(
        PATH,
        os::OPEN_READ | os::OPEN_WRITE | os::OPEN_TRUNCATE,
    ));
    check(get(os::read(fd, &mut byte)) == 0, "truncate EOF");
    get(os::seek(fd, 4, 0));
    get(os::write_all(fd, b"x"));
    get(os::seek(fd, 0, 0));
    let mut hole = [1; 5];
    check(
        get(os::read(fd, &mut hole)) == 5 && hole == [0, 0, 0, 0, b'x'],
        "zero-filled file hole",
    );
    get(os::seek(fd, 4095, 0));
    check(
        get(os::write_fd(fd, b"ab")) == 1,
        "file capacity partial write",
    );
    check(
        os::write_fd(fd, b"b") == Err(os::TOO_LARGE),
        "file capacity error",
    );
    check(get(os::write_fd(fd, b"")) == 0, "zero write at capacity");
    get(os::close(fd));
    check(
        os::open("/bin/sh", os::OPEN_WRITE) == Err(os::READ_ONLY),
        "executable immutable",
    );
    check(
        os::open("/tmp", os::OPEN_READ) == Err(os::IS_DIR),
        "directory open",
    );
    check(
        os::open(PATH, os::OPEN_TRUNCATE) == Err(os::INVALID),
        "invalid flags",
    );
    check(
        os::open("/missing/io", os::OPEN_READ) == Err(os::NOT_FOUND),
        "missing open",
    );

    let [r, w] = get(os::pipe());
    check(os::seek(r, 0, 0) == Err(os::INVALID), "nonseekable pipe");
    check(
        get(os::write_fd(w, &[9; 4096])) == os::PIPE_CAPACITY,
        "pipe capacity short write",
    );
    check(
        unsafe { os::raw_syscall(os::FD_READ, r, u64::MAX, 1, 0) } == os::INVALID,
        "pipe invalid read preflight",
    );
    let mut data = [0; 4096];
    check(get(os::read(r, &mut data[..17])) == 17, "pipe partial read");
    check(get(os::write_fd(w, &[9; 64])) == 17, "pipe available space");
    get(os::dup2(w, 15));
    get(os::close(w));
    check(
        get(os::write_fd(15, b"")) == 0,
        "duplicated pipe writer alive",
    );
    get(os::close(15));
    check(
        get(os::read(r, &mut data)) == os::PIPE_CAPACITY,
        "drain after last writer close",
    );
    check(
        data[..os::PIPE_CAPACITY].iter().all(|&b| b == 9),
        "pipe ring integrity",
    );
    check(get(os::read(r, &mut data)) == 0, "pipe EOF");
    get(os::close(r));
    let [r, w] = get(os::pipe());
    for _ in 0..32 {
        check(
            os::spawn_io("probe child", [r, w, 99]) == Err(os::BAD_FD),
            "failed spawn mapping rollback",
        );
    }
    get(os::dup2(r, w));
    check(
        get(os::read(r, &mut data)) == 0,
        "dup replacement closes last writer",
    );
    get(os::close(r));
    get(os::close(w));
    let [r, w] = get(os::pipe());
    get(os::close(r));
    check(
        os::write_fd(w, b"x") == Err(os::BROKEN_PIPE),
        "closed readers",
    );
    get(os::close(w));

    let [r, w] = get(os::pipe());
    let pid = get(os::spawn_io("probe io-produce", [0, w, 2]));
    get(os::close(w));
    let mut offset = 0;
    loop {
        let len = get(os::read(r, &mut data));
        if len == 0 {
            break;
        }
        for (i, &byte) in data[..len].iter().enumerate() {
            check(
                byte == ((offset + i) % 251) as u8,
                "concurrent writer bytes",
            );
        }
        offset += len;
    }
    check(offset == 40960, "writer larger than capacity completed");
    get(os::close(r));
    check(get(os::wait(pid)) == 0, "writer status");

    let [r, w] = get(os::pipe());
    let pid = get(os::spawn_io("probe io-consume", [r, 1, 2]));
    get(os::close(r));
    for offset in (0..40960).step_by(data.len()) {
        pattern(&mut data, offset);
        get(os::write_all(w, &data));
    }
    get(os::close(w));
    check(get(os::wait(pid)) == 37, "blocked reader and EOF");

    let [r, w] = get(os::pipe());
    let pid = get(os::spawn_io("probe io-read-fault", [r, 1, 2]));
    get(os::close(r));
    check(
        os::write_all(w, &[1; 4096]) == Err(os::BROKEN_PIPE),
        "blocked writer wakes on reader fault",
    );
    get(os::close(w));
    check(get(os::wait(pid)) == 134, "faulting reader status");

    let [r, w] = get(os::pipe());
    let pid = get(os::spawn_io("probe io-leak-fault", [0, w, 2]));
    get(os::close(w));
    check(get(os::read(r, &mut data)) == 0, "faulted writer EOF");
    get(os::close(r));
    check(get(os::wait(pid)) == 134, "faulting writer status");

    for _ in 0..24 {
        let pid = get(os::spawn("probe io-leak-exit"));
        check(get(os::wait(pid)) == 0, "exit cleanup");
        let pid = get(os::spawn("probe io-leak-fault"));
        check(get(os::wait(pid)) == 134, "fault cleanup");
    }
    for _ in 0..32 {
        let mut fds = [0; os::MAX_FDS - 3];
        for fd in &mut fds {
            *fd = get(os::open(PATH, os::OPEN_READ));
        }
        check(
            os::open(PATH, os::OPEN_READ) == Err(os::NO_FDS),
            "descriptor bound",
        );
        check(os::pipe() == Err(os::NO_FDS), "pipe allocation rollback");
        for fd in fds {
            get(os::close(fd));
        }
        let mut pairs = [[0; 2]; 6];
        for pair in &mut pairs {
            *pair = get(os::pipe());
        }
        check(os::pipe() == Err(os::NO_FDS), "two free slots required");
        for pair in pairs {
            for fd in pair {
                get(os::close(fd));
            }
        }
        let mut held = [[0; 3]; 2];
        for entry in &mut held {
            let [control_r, control_w] = get(os::pipe());
            let [ack_r, ack_w] = get(os::pipe());
            let pid = get(os::spawn_io("probe io-hold", [control_r, ack_w, 2]));
            get(os::close(control_r));
            get(os::close(ack_w));
            let mut ack = [0];
            check(
                get(os::read(ack_r, &mut ack)) == 1 && ack[0] == b'R',
                "global capacity child ready",
            );
            *entry = [pid, control_w, ack_r];
        }
        check(os::pipe() == Err(os::NO_FDS), "global pipe limit");
        for [pid, control_w, ack_r] in held {
            get(os::close(control_w));
            check(get(os::wait(pid)) == 0, "global pipe reclamation");
            get(os::close(ack_r));
        }
        for fd in get(os::pipe()) {
            get(os::close(fd));
        }
    }
    os::println!("probe: descriptor offsets, inheritance, capacity, blocking, EOF, broken pipe and exit/fault reclamation OK");
    0
}
