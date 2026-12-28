#![no_std]
#![no_main]
use minik_user as os;
use os::control::set_identity as credentials;
use os::pty as tty;
os::entry!(main);

fn get<T>(result: os::Result<T>) -> T {
    os::require(result, "Console fixture")
}
fn check(value: bool, message: &str) {
    if !value {
        os::fail(message, os::INVALID);
    }
}
fn pause() {
    get(os::thread::sleep_ms(1));
}
fn restored_context() {
    check(
        get(tty::flags(0, None)) == 0 && get(tty::get(0)) == os::Termios::RAW,
        "context revocation restores same live owner mode and shared nonblocking",
    );
}
fn poll(fd: u64) -> u64 {
    let mut fds = [os::PollFd {
        fd: fd as i64,
        events: os::POLL_READ | os::POLL_WRITE,
        revents: 0,
    }];
    get(tty::poll(&mut fds, 0));
    fds[0].revents
}
fn byte(fd: u64) -> u8 {
    let mut value = [0];
    check(get(os::read(fd, &mut value)) == 1, "protocol EOF");
    value[0]
}
fn ack(value: u8) {
    get(os::write_all(1, &[value]));
}
fn denied() {
    check(poll(0) == 0, "unauthorized inherited poll");
    check(
        os::write_fd(0, b"INVALID") == Err(os::PERMISSION),
        "unauthorized tty write",
    );
    check(
        tty::set(0, os::Termios::RAW) == Err(os::PERMISSION),
        "unauthorized mode setter",
    );
    check(
        tty::flags(0, Some(0)) == Err(os::PERMISSION),
        "unauthorized OFD setter",
    );
}
extern "C" fn issuer_reader(_: usize) -> i64 {
    for _ in 0..4 {
        check(poll(0) == 0, "issuer thread cannot poll borrowed input");
        check(
            os::read(0, &mut [0]) == Err(os::WOULD_BLOCK),
            "issuer thread cannot consume real queued input",
        );
        pause();
    }
    0
}
fn receive(fd: u64) -> (u8, u64) {
    let mut data = [0];
    let mut rights = [0; 4];
    loop {
        match tty::recv(fd, &mut data, &mut rights) {
            Err(os::WOULD_BLOCK) => pause(),
            result => {
                check(get(result) == (1, 1), "one genuine transferred descriptor");
                return (data[0], rights[0]);
            }
        }
    }
}
fn receiver() {
    let listener = get(tty::listen("/tmp/console-fixture", 8));
    ack(b'L');
    let mut connection = loop {
        match tty::accept(listener) {
            Err(os::WOULD_BLOCK) => pause(),
            result => break get(result),
        }
    };
    ack(b'C');
    let mut old = 0;
    let mut previous = None;
    loop {
        match byte(2) {
            b'g' => {
                get(credentials(0, 77));
                ack(b'g');
            }
            b'h' => {
                get(credentials(0, 0));
                ack(b'h');
            }
            b's' => {
                get(tty::setsid());
                ack(b's');
            }
            b'c' | b'b' => {
                let active = poll(0) & os::POLL_WRITE != 0;
                check(
                    credentials(u32::MAX as u64 + 1, 0) == Err(os::INVALID),
                    "invalid credential preflight",
                );
                check(
                    unsafe { os::raw_syscall(os::PROCESS_SESSION, 0, 1, 0, 0) } == os::INVALID,
                    "invalid SID preflight",
                );
                get(credentials(0, 0));
                check(
                    (poll(0) & os::POLL_WRITE != 0) == active,
                    "failed/no-op context calls preserve loan state",
                );
                ack(if active { b'b' } else { b'c' });
            }
            b'p' => {
                get(tty::set_group(0, 0));
                check(
                    tty::setsid() == Err(os::PERMISSION),
                    "group leader SID preflight",
                );
                check(
                    poll(old) & os::POLL_WRITE != 0,
                    "failed SID change preserves Active",
                );
                ack(b'p');
            }
            b't' => {
                check(
                    os::jail_enter("/missing-context-root", 1001, 77) == Err(os::NOT_FOUND),
                    "bad jail preflight",
                );
                check(
                    poll(old) & os::POLL_WRITE != 0,
                    "failed jail preserves Active",
                );
                ack(b't');
            }
            b'j' => {
                ack(b'j');
                get(os::jail_enter("/bin", 1001, 77));
                check(
                    get(os::jail_info()).handle != 0,
                    "genuine receiver jail transition",
                );
                check(
                    poll(0) == 0 && tty::flags(0, Some(0)) == Err(os::PERMISSION),
                    "jailed receiver has no physical input authority",
                );
                return;
            }
            b'P' => {
                denied();
                ack(b'P');
            }
            b'Z' => {
                let mut buffer = [1; 4096];
                check(
                    get(tty::recv(connection, &mut buffer, &mut [])) == (4096, 0),
                    "full native channel drained",
                );
                check(buffer == [0; 4096], "full channel original bytes");
                denied();
                ack(b'Z');
            }
            b'B' => {
                let before = get(tty::count());
                let mut data = [0];
                let mut request = os::LocalMessage {
                    buffer: 0,
                    length: 1,
                    count: 4,
                    ..os::LocalMessage::default()
                };
                let result = unsafe {
                    os::raw_syscall(
                        os::LOCAL_RECV,
                        connection,
                        &mut request as *mut _ as u64,
                        0,
                        0,
                    )
                };
                check(result == os::INVALID, "recv bad output preflight");
                check(
                    tty::recv(connection, &mut data, &mut []) == Err(os::NO_FDS),
                    "recv capacity failure without consume",
                );
                check(
                    get(tty::count()) == before,
                    "failed recv no installed descriptors",
                );
                denied();
                ack(b'B');
            }
            b'A' => {
                let (_, fd) = receive(connection);
                old = fd;
                check(
                    poll(fd) & os::POLL_WRITE != 0,
                    "actual receiver write authority",
                );
                check(
                    poll(0) & os::POLL_WRITE != 0,
                    "inherited alias same current OFD",
                );
                get(tty::flags(fd, Some(os::FD_NONBLOCK)));
                get(tty::set(fd, os::Termios::COOKED));
                check(
                    get(tty::get(0)) == os::Termios::COOKED,
                    "real shared cooked state",
                );
                ack(b'A');
            }
            b'W' => {
                while poll(old) & os::POLL_READ == 0 {
                    pause();
                }
                ack(b'W');
            }
            b'R' => {
                let duplicate = get(tty::dup(old));
                let mut data = [0; 2];
                check(
                    get(os::read(0, &mut data)) == 2 && data == *b"Q\n",
                    "inherited alias real input",
                );
                check(
                    get(os::read(duplicate, &mut data)) == 2 && data == *b"R\n",
                    "dup alias real input",
                );
                get(os::close(duplicate));
                ack(b'R');
            }
            b'D' => {
                denied();
                ack(b'D');
            }
            b'O' => {
                let (tag, fd) = receive(connection);
                check(tag == b'O', "old queued rights record");
                check(
                    poll(fd) == 0 && os::write_fd(fd, b"INVALID") == Err(os::PERMISSION),
                    "old rights.at must not consume new authorization",
                );
                get(os::close(fd));
                ack(b'O');
            }
            b'N' => {
                let (tag, fd) = receive(connection);
                check(tag == b'N', "new queued rights record");
                check(
                    poll(fd) & os::POLL_WRITE != 0 && poll(old) & os::POLL_WRITE != 0,
                    "new pair authorizes old aliases",
                );
                get(tty::flags(old, Some(os::FD_NONBLOCK)));
                get(tty::set(fd, os::Termios::COOKED));
                if fd != old {
                    get(os::close(fd));
                }
                ack(b'N');
            }
            b'F' => {
                let (_, fd) = receive(connection);
                check(
                    os::write_fd(fd, b"INVALID") == Err(os::BAD_FD),
                    "transferred non-TTY stays readonly",
                );
                get(os::close(fd));
                ack(b'F');
            }
            b'I' => {
                previous = Some(connection);
                connection = get(tty::accept(listener));
                ack(b'I');
            }
            b'J' => {
                get(os::close(previous.take().expect("old connection")));
                check(
                    poll(old) & os::POLL_WRITE != 0,
                    "old connection close cannot revoke new current pair",
                );
                ack(b'J');
            }
            b'V' => {
                check(
                    poll(old) & os::POLL_WRITE != 0,
                    "new authority includes old aliases after old sender close",
                );
                ack(b'V');
            }
            b'K' => {
                check(old == 0, "replacement has only inherited Console alias");
                get(os::close(old));
                ack(b'K');
            }
            b'X' => return,
            _ => os::fail("unknown receiver command", os::INVALID),
        }
    }
}
fn sender() {
    let connection = get(tty::connect("/tmp/console-fixture"));
    ack(b'C');
    loop {
        match byte(2) {
            b'A' => {
                get(tty::send(connection, b"A", &[0]));
                ack(b'A');
            }
            b'O' => {
                get(tty::send(connection, b"O", &[0]));
                ack(b'O');
            }
            b'g' => {
                get(credentials(0, 77));
                ack(b'g');
            }
            b'h' => {
                get(credentials(0, 0));
                ack(b'h');
            }
            b's' => {
                get(tty::setsid());
                ack(b's');
            }
            b'X' => return,
            _ => os::fail("unknown context sender command", os::INVALID),
        }
    }
}
fn sibling() {
    ack(b'S');
    loop {
        match byte(2) {
            b'D' => {
                denied();
                check(
                    os::read(0, &mut [0]) == Err(os::WOULD_BLOCK),
                    "sibling cannot consume queued input",
                );
                check(
                    os::runtime::console_owner(0) == Err(os::PERMISSION),
                    "inherited server cannot claim controller",
                );
                ack(b'D');
            }
            b'M' => {
                get(tty::flags(0, Some(0)));
                get(tty::set(0, os::Termios::RAW));
                ack(b'M');
            }
            b'X' => return,
            _ => os::fail("unknown sibling command", os::INVALID),
        }
    }
}
struct Child {
    pid: u64,
    command: u64,
    reply: u64,
}
impl Child {
    fn new(mode: &str) -> Self {
        let input = get(os::pipe());
        let output = get(os::pipe());
        let pid = get(os::spawn_io(mode, [0, output[1], input[0]]));
        get(os::close(input[0]));
        get(os::close(output[1]));
        Self {
            pid,
            command: input[1],
            reply: output[0],
        }
    }
    fn context_receiver() -> (Child, u64) {
        let receiver = Child::new("/bin/sh receiver");
        check(byte(receiver.reply) == b'L', "context listener");
        let connection = get(tty::connect("/tmp/console-fixture"));
        check(byte(receiver.reply) == b'C', "context receiver connection");
        (receiver, connection)
    }
    fn context_tests() {
        let (receiver, connection) = Self::context_receiver();
        receiver.run(b'g');
        get(tty::send(connection, b"O", &[0]));
        receiver.run(b'h');
        receiver.run(b'O');
        get(credentials(0, 77));
        get(tty::send(connection, b"O", &[0]));
        get(credentials(0, 0));
        receiver.run(b'O');
        get(tty::send(connection, b"O", &[0]));
        receiver.run(b'g');
        receiver.run(b'h');
        receiver.run(b'O');
        get(tty::send(connection, b"O", &[0]));
        get(credentials(0, 77));
        get(credentials(0, 0));
        receiver.run(b'O');
        get(tty::send(connection, b"A", &[0]));
        receiver.run(b'c');
        receiver.run(b'A');
        receiver.run(b'b');
        receiver.run(b'g');
        restored_context();
        receiver.run(b'h');
        receiver.run(b'D');
        get(tty::send(connection, b"A", &[0]));
        receiver.run(b'A');
        get(credentials(0, 77));
        restored_context();
        get(credentials(0, 0));
        receiver.run(b'D');
        get(tty::send(connection, b"O", &[0]));
        receiver.run(b's');
        receiver.run(b'O');
        get(tty::send(connection, b"O", &[0]));
        receiver.run(b'O');
        receiver.stop();
        get(os::close(connection));
        os::println!("CONSOLE_CONTEXT_IDENTITY_PENDING_ACTIVE_PREFLIGHT_OK");
        let (receiver, connection) = Self::context_receiver();
        get(tty::send(connection, b"A", &[0]));
        receiver.run(b'A');
        receiver.run(b'p');
        receiver.stop();
        get(os::close(connection));
        restored_context();
        let (receiver, connection) = Self::context_receiver();
        get(tty::send(connection, b"A", &[0]));
        receiver.run(b'A');
        receiver.run(b's');
        restored_context();
        receiver.run(b'D');
        receiver.stop();
        get(os::close(connection));
        for active in [false, true] {
            let (receiver, connection) = Self::context_receiver();
            get(tty::send(
                connection,
                if active { b"A" } else { b"O" },
                &[0],
            ));
            if active {
                receiver.run(b'A');
                receiver.run(b't');
            }
            receiver.run(b'j');
            check(
                get(os::wait(receiver.pid)) == 0,
                "jailed receiver actual exit",
            );
            get(os::close(receiver.command));
            get(os::close(receiver.reply));
            get(os::close(connection));
            restored_context();
        }
        os::println!("CONSOLE_CONTEXT_SID_RECEIVER_JAIL_AND_NO_REVIVAL_OK");
        let receiver = Child::new("/bin/sh receiver");
        check(byte(receiver.reply) == b'L', "separate-controller listener");
        let sender = Child::new("/bin/sh sender");
        check(
            byte(sender.reply) == b'C' && byte(receiver.reply) == b'C',
            "actual peer sender",
        );
        get(os::runtime::console_owner(sender.pid));
        sender.run(b'g');
        sender.run(b'O');
        sender.run(b'h');
        receiver.run(b'O');
        get(credentials(0, 77));
        sender.run(b'O');
        get(credentials(0, 0));
        receiver.run(b'O');
        sender.run(b'O');
        get(credentials(0, 77));
        get(credentials(0, 0));
        receiver.run(b'O');
        sender.run(b'A');
        receiver.run(b'A');
        get(credentials(0, 0));
        check(
            unsafe { os::raw_syscall(os::PROCESS_SESSION, 0, 1, 0, 0) } == os::INVALID,
            "controller SID preflight",
        );
        receiver.run(b'V');
        get(credentials(0, 77));
        restored_context();
        get(credentials(0, 0));
        receiver.run(b'D');
        sender.run(b'A');
        receiver.run(b'A');
        sender.run(b'g');
        restored_context();
        sender.run(b'h');
        receiver.run(b'D');
        sender.run(b'O');
        sender.run(b's');
        receiver.run(b'O');
        sender.run(b'O');
        receiver.run(b'O');
        sender.stop();
        receiver.stop();
        get(os::runtime::console_owner(0));
        let receiver = Child::new("/bin/sh receiver");
        check(byte(receiver.reply) == b'L', "active issuer SID listener");
        let sender = Child::new("/bin/sh sender");
        check(
            byte(sender.reply) == b'C' && byte(receiver.reply) == b'C',
            "active issuer peer",
        );
        get(os::runtime::console_owner(sender.pid));
        sender.run(b'A');
        receiver.run(b'A');
        sender.run(b's');
        restored_context();
        receiver.run(b'D');
        sender.stop();
        receiver.stop();
        get(os::runtime::console_owner(0));
        let receiver = Child::new("/bin/sh receiver");
        check(byte(receiver.reply) == b'L', "controller SID listener");
        let sender = Child::new("/bin/sh sender");
        check(
            byte(sender.reply) == b'C' && byte(receiver.reply) == b'C',
            "controller SID peers",
        );
        get(os::runtime::console_owner(sender.pid));
        if cfg!(context_controller_pending) {
            sender.run(b'O');
        } else {
            sender.run(b'A');
            receiver.run(b'A');
        }
        get(tty::setsid());
        restored_context();
        receiver.run(if cfg!(context_controller_pending) {
            b'O'
        } else {
            b'D'
        });
        sender.run(b'O');
        receiver.run(b'O');
        sender.stop();
        receiver.stop();
        get(os::runtime::console_owner(0));
        os::println!("CONSOLE_CONTEXT_DISTINCT_ISSUER_CONTROLLER_AND_SID_OK");
    }
    fn run(&self, command: u8) {
        get(os::write_all(self.command, &[command]));
        check(byte(self.reply) == command, "child assertion/ack");
    }
    fn stop(self) {
        get(os::write_all(self.command, b"X"));
        check(get(os::wait(self.pid)) == 0, "child exit");
        get(os::close(self.command));
        get(os::close(self.reply));
    }
}
fn principal() {
    get(os::runtime::console_owner(0));
    get(tty::set(0, os::Termios::RAW));
    get(tty::flags(0, Some(0)));
    let baseline = get(os::memory_info()).free_pages;
    let original_fds = get(tty::count());
    let receiver = Child::new("/bin/sh receiver");
    check(byte(receiver.reply) == b'L', "listener startup");
    let sibling = Child::new("/bin/sh sibling");
    check(byte(sibling.reply) == b'S', "sibling startup");
    let connection = get(tty::connect("/tmp/console-fixture"));
    check(byte(receiver.reply) == b'C', "connection startup");
    get(tty::flags(connection, Some(os::FD_NONBLOCK)));
    check(
        tty::send(connection, b"", &[0]) == Err(os::INVALID),
        "empty send no grant",
    );
    check(
        tty::send(connection, b"A", &[os::MAX_FDS as u64]) == Err(os::BAD_FD),
        "invalid sender FD no grant",
    );
    receiver.run(b'P');
    check(
        get(tty::send(connection, &[0; 4096], &[])) == 4096,
        "fill native channel",
    );
    check(
        tty::send(connection, b"A", &[0]) == Err(os::WOULD_BLOCK),
        "failed full-channel send no grant/reference leak",
    );
    receiver.run(b'Z');
    get(tty::send(connection, b"A", &[0]));
    receiver.run(b'B');
    receiver.run(b'A');
    os::println!("CONSOLE_FIXTURE_INPUT_READY");
    get(os::write_all(receiver.command, b"W"));
    check(byte(receiver.reply) == b'W', "real physical input queued");
    check(poll(0) == 0, "issuer excluded while active");
    check(
        os::read(0, &mut [0]) == Err(os::WOULD_BLOCK),
        "issuer cannot consume queued input",
    );
    check(
        os::write_fd(0, b"INVALID") == Err(os::PERMISSION),
        "issuer no active RW write",
    );
    let readers = [
        get(os::thread::Thread::spawn(issuer_reader, 0)),
        get(os::thread::Thread::spawn(issuer_reader, 0)),
        get(os::thread::Thread::spawn(issuer_reader, 0)),
    ];
    for reader in readers {
        check(get(reader.join()) == 0, "shared-PID issuer reader cleanup");
    }
    sibling.run(b'D');
    receiver.run(b'R');
    get(tty::flags(0, Some(0)));
    check(
        get(tty::get(0)) == os::Termios::RAW && get(tty::flags(0, None)) == 0,
        "issuer setter restores snapshot then applies setting",
    );
    receiver.run(b'D');
    os::println!("CONSOLE_FIXTURE_EXCLUSIVE_READ_AND_RECLAIM_OK");
    get(tty::send(connection, b"O", &[0]));
    get(os::runtime::console_owner(sibling.pid));
    get(os::runtime::console_owner(0));
    get(tty::send(connection, b"N", &[0]));
    receiver.run(b'O');
    receiver.run(b'N');
    get(os::runtime::console_owner(sibling.pid));
    sibling.run(b'M');
    get(os::runtime::console_owner(0));
    check(
        get(tty::flags(0, None)) == 0 && get(tty::get(0)) == os::Termios::RAW,
        "new owner mutation not overwritten by stale restore",
    );
    receiver.run(b'D');
    os::println!("CONSOLE_FIXTURE_EPOCH_AT_AND_ALIASES_OK");
    let created = get(os::open(
        "/tmp/console-readonly",
        os::OPEN_CREATE | os::OPEN_WRITE,
    ));
    get(os::write_all(created, b"readonly"));
    get(os::close(created));
    let file = get(os::open("/tmp/console-readonly", os::OPEN_READ));
    let pipe = get(os::pipe());
    check(
        os::write_fd(file, b"INVALID") == Err(os::BAD_FD),
        "file readonly intact",
    );
    check(
        os::write_fd(pipe[0], b"INVALID") == Err(os::BAD_FD),
        "pipe readonly intact",
    );
    for fd in [file, pipe[0]] {
        get(tty::send(connection, b"F", &[fd]));
        receiver.run(b'F');
    }
    for fd in [file, pipe[0], pipe[1]] {
        get(os::close(fd));
    }
    let replacement = get(tty::connect("/tmp/console-fixture"));
    receiver.run(b'I');
    get(tty::send(replacement, b"N", &[0]));
    receiver.run(b'N');
    get(os::close(connection));
    receiver.run(b'V');
    receiver.run(b'J');
    get(os::close(replacement));
    check(
        get(tty::flags(0, None)) == 0 && get(tty::get(0)) == os::Termios::RAW,
        "active endpoint close restores snapshot",
    );
    receiver.run(b'D');
    let pending = get(tty::connect("/tmp/console-fixture"));
    receiver.run(b'I');
    get(tty::send(pending, b"O", &[0]));
    get(os::close(pending));
    receiver.run(b'O');
    receiver.run(b'D');
    os::println!("CONSOLE_FIXTURE_ENDPOINT_CLOSE_PENDING_OK");
    let death = get(tty::connect("/tmp/console-fixture"));
    receiver.run(b'I');
    get(tty::send(death, b"N", &[0]));
    // A queued grant must expire with the receiver before it ever consumes it.
    get(os::runtime::kill(receiver.pid));
    check(get(os::wait(receiver.pid)) == 137, "real receiver death");
    check(
        get(tty::flags(0, None)) == 0 && get(tty::get(0)) == os::Termios::RAW,
        "death restores same live OFD and owner mode",
    );
    get(os::close(receiver.command));
    get(os::close(receiver.reply));
    check(
        tty::send(death, b"N", &[0]) == Err(os::BROKEN_PIPE),
        "dead receiver cannot retain pending input authority",
    );
    get(os::close(death));
    let receiver = Child::new("/bin/sh receiver");
    check(
        byte(receiver.reply) == b'L',
        "new receiver/listener after death",
    );
    let connection = get(tty::connect("/tmp/console-fixture"));
    check(
        byte(receiver.reply) == b'C',
        "fresh actual connection generation",
    );
    get(tty::send(connection, b"N", &[0]));
    receiver.run(b'N');
    receiver.run(b'K');
    check(
        get(tty::flags(0, None)) == 0 && get(tty::get(0)) == os::Termios::RAW,
        "last receiver alias close revokes and restores before slot reuse",
    );
    get(tty::send(connection, b"N", &[0]));
    receiver.run(b'N');
    get(os::runtime::kill(receiver.pid));
    check(
        get(os::wait(receiver.pid)) == 137,
        "active replacement receiver death",
    );
    check(
        get(tty::flags(0, None)) == 0 && get(tty::get(0)) == os::Termios::RAW,
        "active receiver death restores original mode and nonblocking",
    );
    get(os::close(receiver.command));
    get(os::close(receiver.reply));
    get(os::close(connection));
    sibling.stop();
    Child::context_tests();
    pause();
    check(get(tty::count()) == original_fds, "no installed FD leaks");
    let final_memory = get(os::memory_info());
    check(
        final_memory.free_pages == baseline,
        "exact child and queued-right reclamation",
    );
    os::println!(
        "CONSOLE_FIXTURE_READONLY_DEATH_RECLAIM_OK free={}",
        baseline
    );
    os::halt()
}
fn main() -> i32 {
    match get(os::argv()).iter().nth(1) {
        Some("receiver") => receiver(),
        Some("sibling") => sibling(),
        Some("sender") => sender(),
        None => principal(),
        _ => os::fail("unknown fixture role", os::INVALID),
    }
    0
}
