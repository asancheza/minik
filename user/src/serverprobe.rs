use crate::{check, os};

fn get<T>(value: os::Result<T>) -> T {
    os::require(value, "netprobe: server")
}

fn listener(port: u16, backlog: usize) -> os::Socket {
    let s = get(os::Socket::new(os::TCP));
    get(s.bind(os::SocketAddress::new([0; 4], port)));
    get(s.listen(backlog));
    s
}

fn connect(port: u16) -> os::Socket {
    let s = get(os::Socket::new(os::TCP));
    get(s.connect(os::SocketAddress::new([10, 0, 2, 15], port), 1000));
    s
}

fn wait(ms: u64) {
    let start = get(os::monotonic_ms());
    while get(os::monotonic_ms()) - start < ms {
        os::yield_now();
    }
}

fn full_table() {
    let mut sockets = [const { None }; 16];
    for slot in &mut sockets {
        *slot = Some(get(os::Socket::new(os::TCP)));
    }
    check(
        matches!(os::Socket::new(os::TCP), Err(os::NO_MEMORY)),
        "server table bound",
    );
}

pub fn main<'a>(mut args: impl Iterator<Item = &'a str>) -> i32 {
    match args.next() {
        Some("foreign") => {
            let handle = args.next().expect("handle").parse::<u64>().expect("handle");
            let mut peer = os::SocketAddress::default();
            for operation in [os::SOCKET_ACCEPT, os::SOCKET_LOCAL, os::SOCKET_LISTEN] {
                let b = if operation == os::SOCKET_LISTEN {
                    1
                } else {
                    &mut peer as *mut _ as u64
                };
                check(
                    unsafe { os::raw_syscall(operation, handle, b, 0, 0) } == os::BAD_SOCKET,
                    "foreign listener",
                );
            }
            return 0;
        }
        Some("exit" | "fault") => {
            let fault = args.next().is_some();
            let l = listener(41001, 2);
            let c = connect(41001);
            let (s, _) = get(l.accept(0));
            let pending = connect(41001);
            core::mem::forget((l, c, s, pending));
            if fault {
                unsafe { core::arch::asm!("ud2", options(noreturn)) };
            }
            os::exit(0);
        }
        Some("wire") => {
            let l = listener(42000, 2);
            os::println!("serverprobe: wire ready");
            let (s, _) = get(l.accept(5000));
            get(l.close());
            os::println!("serverprobe: wire accepted");
            let mut buffer = [0; 16];
            let n = get(s.recv(&mut buffer, 5000));
            check(&buffer[..n] == b"hello", "wire payload");
            get(s.send_all(b"reply", 3000));
            check(get(s.recv(&mut buffer, 5000)) == 0, "wire EOF");
            get(s.close());
            os::println!("serverprobe: wire complete");
            return 0;
        }
        Some("pending") => {
            let l = listener(42000, 2);
            os::println!("serverprobe: pending ready");
            wait(3500);
            check(
                matches!(l.try_accept(), Err(os::WOULD_BLOCK)),
                "pending rollback",
            );
            drop(l);
            full_table();
            os::println!("serverprobe: pending reclaimed");
            return 0;
        }
        Some("idle") => {
            let l = listener(42000, 2);
            os::println!("serverprobe: idle ready");
            wait(6000);
            check(
                matches!(l.try_accept(), Err(os::WOULD_BLOCK)),
                "unaccepted expiry",
            );
            drop(l);
            full_table();
            os::println!("serverprobe: idle reclaimed");
            return 0;
        }
        Some("close") => {
            let l = listener(42000, 2);
            os::println!("serverprobe: close ready");
            wait(1000);
            get(l.close());
            full_table();
            os::println!("serverprobe: close reclaimed");
            return 0;
        }
        Some("reset") => {
            let l = listener(42000, 2);
            os::println!("serverprobe: reset ready");
            let (s, _) = get(l.accept(5000));
            os::println!("serverprobe: reset accepted");
            check(
                s.recv(&mut [0; 16], 5000) == Err(os::CONNECTION_RESET),
                "accepted reset",
            );
            drop((l, s));
            full_table();
            os::println!("serverprobe: reset reclaimed");
            return 0;
        }
        None => {}
        Some(_) => os::fail("netprobe: server mode", os::INVALID),
    }
    let udp = get(os::Socket::new(os::UDP));
    check(udp.listen(1) == Err(os::INVALID), "UDP listen");
    check(
        matches!(udp.try_accept(), Err(os::NOT_LISTENING)),
        "UDP accept",
    );
    drop(udp);
    let l = get(os::Socket::new(os::TCP));
    check(l.local_address().is_ok(), "ephemeral local query");
    check(
        l.listen(0) == Err(os::INVALID) && l.listen(os::MAX_BACKLOG + 1) == Err(os::INVALID),
        "backlog bounds",
    );
    for address in [
        os::SocketAddress::new([0; 4], 0),
        os::SocketAddress::new([1, 2, 3, 4], 41000),
        os::SocketAddress {
            address: [0; 4],
            port: 41000,
            reserved: [1, 0],
        },
    ] {
        check(l.bind(address) == Err(os::INVALID), "bind address");
    }
    get(l.bind(os::SocketAddress::new([0; 4], 41000)));
    get(l.listen(1));
    check(l.listen(1) == Err(os::INVALID), "relisten");
    check(
        l.bind(os::SocketAddress::new([0; 4], 41002)) == Err(os::INVALID),
        "listener rebind",
    );
    check(
        l.connect(os::SocketAddress::new([10, 0, 2, 15], 41002), 100) == Err(os::INVALID),
        "listener connect",
    );
    check(
        matches!(l.try_accept(), Err(os::WOULD_BLOCK)),
        "empty accept",
    );
    check(
        matches!(l.accept(20), Err(os::TIMED_OUT)),
        "cooperative accept timeout",
    );
    check(
        matches!(l.accept(5001), Err(os::INVALID)),
        "accept timeout bound",
    );
    let c = connect(41000);
    check(
        unsafe { os::raw_syscall(os::SOCKET_CLOSE, c.handle() + 1, 0, 0, 0) } == os::BAD_SOCKET,
        "unaccepted handle is private",
    );
    let rejected = get(os::Socket::new(os::TCP));
    check(
        rejected.connect(os::SocketAddress::new([10, 0, 2, 15], 41000), 100)
            == Err(os::CONNECTION_REFUSED),
        "backlog refusal",
    );
    drop(rejected);
    for bad in [0, 0x400000, u64::MAX - 3] {
        check(
            unsafe { os::raw_syscall(os::SOCKET_ACCEPT, l.handle(), bad, 0, 0) } == os::INVALID,
            "invalid accept pointer",
        );
        check(
            unsafe { os::raw_syscall(os::SOCKET_LOCAL, l.handle(), bad, 0, 0) } == os::INVALID,
            "invalid local pointer",
        );
    }
    let (s, peer) = get(l.accept(0));
    check(peer == get(c.local_address()), "accepted peer");
    check(get(s.local_address()).port == 41000, "accepted local port");
    check(
        matches!(l.try_accept(), Err(os::WOULD_BLOCK)),
        "single consumption",
    );
    get(c.send_all(b"client", 1000));
    let mut bad = os::SocketIo {
        buffer: 0x400000,
        length: 16,
        ..Default::default()
    };
    check(
        unsafe { os::raw_syscall(os::SOCKET_RECV, s.handle(), &mut bad as *mut _ as u64, 0, 0) }
            == os::INVALID,
        "accepted invalid receive pointer",
    );
    let mut bytes = [0; 16];
    check(
        get(s.recv(&mut bytes, 0)) == 6 && &bytes[..6] == b"client",
        "accepted data preserved",
    );
    get(s.send_all(b"server", 1000));
    check(
        get(c.recv(&mut bytes, 0)) == 6 && &bytes[..6] == b"server",
        "accepted full duplex",
    );
    let pending = connect(41000);
    use core::fmt::Write;
    let mut text = os::buffer::Buffer::<64>::default();
    write!(text, "netprobe server foreign {}", l.handle()).expect("command");
    let child = get(os::spawn(text.text()));
    check(get(os::wait(child)) == 0, "listener PID ownership");
    let handle = l.handle();
    get(l.close());
    check(
        unsafe {
            os::raw_syscall(
                os::SOCKET_ACCEPT,
                handle,
                &mut os::SocketAddress::default() as *mut _ as u64,
                0,
                0,
            )
        } == os::BAD_SOCKET,
        "closed listener handle",
    );
    let contender = get(os::Socket::new(os::TCP));
    check(
        contender.bind(os::SocketAddress::new([0; 4], 41000)) == Err(os::ADDRESS_IN_USE),
        "accepted port reservation",
    );
    drop(contender);
    check(
        pending.recv(&mut bytes, 0) == Err(os::CONNECTION_RESET),
        "listener pending reset",
    );
    get(s.send_all(b"alive", 1000));
    check(
        get(c.recv(&mut bytes, 0)) == 5 && &bytes[..5] == b"alive",
        "accepted lifetime independent",
    );
    drop((s, c, pending));
    let l = listener(41000, 3);
    let clients = [connect(41000), connect(41000), connect(41000)];
    for client in &clients {
        let (s, peer) = get(l.accept(0));
        check(peer == get(client.local_address()), "accept FIFO");
        drop(s);
    }
    drop((l, clients));
    for _ in 0..20 {
        let l = listener(41000, 1);
        let c = connect(41000);
        let (s, _) = get(l.accept(0));
        drop((l, c, s));
    }
    let l = listener(41000, 1);
    let c = get(os::Socket::new(os::TCP));
    let mut fillers = [const { None }; 14];
    for slot in &mut fillers {
        *slot = Some(get(os::Socket::new(os::UDP)));
    }
    check(
        c.connect(os::SocketAddress::new([10, 0, 2, 15], 41000), 100)
            == Err(os::CONNECTION_REFUSED),
        "full table refusal",
    );
    drop((l, c, fillers));
    for command in ["netprobe server exit", "netprobe server fault now"] {
        let child = get(os::spawn(command));
        let status = get(os::wait(child));
        check(
            status == if command.ends_with("now") { 134 } else { 0 },
            "server exit/fault",
        );
        full_table();
        drop(listener(41001, 1));
    }
    full_table();
    os::println!("netprobe: server bounds, pointers, ownership, duplex, lifetime and cleanup OK");
    0
}
