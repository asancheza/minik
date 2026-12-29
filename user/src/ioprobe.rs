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

fn independent_progress() {
    let before = get(os::monotonic_ms());
    check(
        get(os::memory_info()).free_pages > 0,
        "I/O-independent memory diagnostics",
    );
    let mut cpus = 0;
    while get(os::cpu_info(cpus)).is_some() {
        cpus += 1;
    }
    check((1..=4).contains(&cpus), "I/O-independent CPU diagnostics");
    let mut value = 17u64;
    for i in 0..200_000u64 {
        value = core::hint::black_box(value.wrapping_mul(3).wrapping_add(i));
    }
    check(
        value != 17 && get(os::monotonic_ms()) >= before,
        "I/O-independent user execution and clock",
    );
    os::println!("probe: independent user/clock/cpu/memory/console progress");
}

extern "C" fn retire(fault: usize) -> i64 {
    get(os::thread::sleep_ms(200));
    if fault != 0 {
        unsafe {
            core::arch::asm!("ud2", options(noreturn));
        }
    }
    os::exit(37)
}

fn pending_retirement(args: &str) -> i32 {
    let fault = args.split_whitespace().nth(2) == Some("fault");
    let port = args
        .split_whitespace()
        .nth(3)
        .unwrap()
        .parse::<u16>()
        .unwrap();
    let listener = get(os::Socket::new(os::TCP));
    get(listener.bind(os::SocketAddress::new([0; 4], port)));
    get(listener.listen(1));
    os::println!("probe: retirement listening");
    let (stream, _) = get(listener.accept(5000));
    let _retiring = get(os::thread::Thread::spawn(retire, usize::from(fault)));
    os::println!("probe: retirement receive armed");
    let _ = stream.recv(&mut [0; 64], 5000);
    os::println!("probe: ERROR retired receive returned to user");
    1
}

fn isolated_jail_progress(command: &str) -> i64 {
    let pair = get(os::pty::open());
    get(os::pty::set(pair.slave, os::Termios::RAW));
    get(os::pty::flags(pair.master, Some(os::FD_NONBLOCK)));
    let argv = get(os::arguments::parse(command));
    // Jail entry transfers its controlling PTY session; never reuse the caller's.
    // Explicit RAM cwd also avoids reconstructing the caller's held disk cwd.
    let pid = get(os::pty::spawn_command_extended(
        "/bin/probe",
        command,
        &argv,
        &os::EnvVectorExt::EMPTY,
        "/",
        pair.slave,
    ));
    get(os::close(pair.slave));
    let mut output = [0; 512];
    loop {
        let status = get(os::runtime::wait_poll(pid));
        loop {
            match os::read(pair.master, &mut output) {
                Ok(0) | Err(os::WOULD_BLOCK) => break,
                Ok(count) => get(os::write_all(1, &output[..count])),
                Err(error) => os::fail("probe: isolated jail output", error),
            }
        }
        if let Some(status) = status {
            get(os::close(pair.master));
            return status;
        }
        get(os::pty::poll(
            &mut [os::PollFd {
                fd: pair.master as i64,
                events: os::POLL_READ,
                revents: 0,
            }],
            20,
        ));
    }
}

fn pending_disk(args: &str) -> i32 {
    let count = args
        .split_whitespace()
        .nth(2)
        .unwrap()
        .parse::<usize>()
        .unwrap();
    check((1..=4).contains(&count), "bounded disk concurrency");
    let timeout = args.split_whitespace().nth(3) == Some("timeout");
    get(os::chdir("/data"));
    let fd = get(os::open("/data/io-pending", os::OPEN_READ | os::OPEN_WRITE));
    let mut children = [0; 4];
    for (index, child) in children[..count].iter_mut().enumerate() {
        let mut command = os::buffer::Buffer::<96>::default();
        use core::fmt::Write;
        write!(
            command,
            "probe io-disk-write {} {} {}",
            fd,
            index,
            if timeout { "timeout" } else { "success" }
        )
        .unwrap();
        *child = get(os::spawn(core::str::from_utf8(command.bytes()).unwrap()));
    }
    os::println!("probe: disk jobs ready");
    let mut go = [0];
    check(
        get(os::read(0, &mut go)) == 1 && go == [b'G'],
        "host confirms real suspended I/O",
    );
    super::fs_tests::progress();
    check(
        isolated_jail_progress("probe jail-ram-progress") == 0,
        "RAM jail progress during held disk I/O",
    );
    check(
        isolated_jail_progress("probe jail-global-progress") == 0,
        "global-root jail RAM progress during held disk I/O",
    );
    independent_progress();
    for child in &children[..count] {
        check(
            get(os::wait(*child)) == if timeout { 37 } else { 0 },
            "pending disk child result",
        );
    }
    if !timeout {
        get(os::seek(fd, 0, 0));
        let mut bytes = [0; 4096];
        check(
            get(os::read(fd, &mut bytes)) == count * 1024,
            "shared OFD complete offset",
        );
        let mut seen = 0;
        for chunk in bytes[..count * 1024].chunks(1024) {
            let value = chunk[0] as usize;
            check(
                value > 0 && value <= count && chunk.iter().all(|&b| b as usize == value),
                "ordered noninterleaved writes",
            );
            check(seen & (1 << value) == 0, "each writer exactly once");
            seen |= 1 << value;
        }
    }
    get(os::close(fd));
    os::println!("probe: pending disk jobs drained");
    0
}

pub fn run(args: &str) -> i32 {
    let mode = args.split_whitespace().nth(1).unwrap_or("");
    match mode {
        "io-retire" => return pending_retirement(args),
        "io-disk" => return pending_disk(args),
        "io-disk-write" => {
            let fd = args
                .split_whitespace()
                .nth(2)
                .unwrap()
                .parse::<u64>()
                .unwrap();
            let index = args
                .split_whitespace()
                .nth(3)
                .unwrap()
                .parse::<u8>()
                .unwrap();
            let timeout = args.split_whitespace().nth(4) == Some("timeout");
            let result = os::write_fd(fd, &[index + 1; 1024]);
            if timeout {
                check(
                    result == Err(os::TIMED_OUT),
                    "ambiguous disk timeout reaches every queued caller",
                );
                return 37;
            }
            check(get(result) == 1024, "disk write acknowledged exactly once");
            return 0;
        }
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
    let descriptors = get(os::pty::count());
    let [reader, writer] = get(os::pipe());
    let mut untouched = [0xa5];
    check(os::read(writer, &mut untouched) == Err(os::BAD_FD)
        && untouched == [0xa5], "write-only read");
    check(os::write_fd(reader, b"x") == Err(os::BAD_FD), "read-only write");
    get(os::close(writer));
    check(get(os::read(reader, &mut untouched)) == 0 && untouched == [0xa5],
        "failed access preserves pipe bytes");
    get(os::close(reader));
    check(get(os::pty::count()) == descriptors, "access probe descriptor reclamation");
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
    let readonly = get(os::open(PATH, os::OPEN_READ));
    let writeonly = get(os::open(PATH, os::OPEN_WRITE));
    check(os::write_fd(readonly, b"x") == Err(os::BAD_FD)
        && get(os::seek(readonly, 0, 1)) == 0, "readonly file write preserves offset");
    check(os::read(writeonly, &mut untouched) == Err(os::BAD_FD)
        && untouched == [0xa5] && get(os::seek(writeonly, 0, 1)) == 0,
        "writeonly file read preserves buffer and offset");
    let mut original = [0; 6];
    check(get(os::read(readonly, &mut original)) == 6 && &original == b"abcdef",
        "failed file access preserves bytes");
    get(os::close(readonly));
    get(os::close(writeonly));
    check(get(os::pty::count()) == descriptors + 1, "file access probe reclamation");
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
