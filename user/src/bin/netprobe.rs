#![no_std]
#![no_main]
use minik_user as os;
#[path = "../serverprobe.rs"]
mod serverprobe;
os::entry!(main);

fn check(value: bool, message: &str) {
    if !value {
        os::println!("netprobe: FAILED: {}", message);
        os::exit(1);
    }
}

fn main() -> i32 {
    let mut args_buffer = [0; os::MAX_ARGS];
    let args = os::require(os::args(&mut args_buffer), "netprobe: args");
    let mut args = args.split_whitespace().skip(1);
    match args.next() {
        Some("cancel-config") => {
            let command = if args.next() == Some("renew") {
                "ip renew 5000"
            } else {
                "ip dhcp 5000"
            };
            let before = os::require(os::network_info(), "netprobe: cancellation info");
            let lease = os::require(os::network_lease(), "netprobe: cancellation lease");
            let frames = os::require(os::runtime::memory_info(), "netprobe: cancellation frames")
                .free_frames;
            let pid = os::require(os::spawn(command), "netprobe: configuration child");
            os::require(os::thread::sleep_ms(60), "netprobe: readiness wait");
            check(
                matches!(os::Socket::new(os::UDP), Err(os::BUSY)),
                "DHCP transaction did not start",
            );
            os::println!("netprobe: DHCP cancellation ready");
            os::require(os::read(0, &mut [0; 1]), "netprobe: cancellation trigger");
            let start = os::require(os::monotonic_ms(), "netprobe: kill clock");
            os::require(os::runtime::kill(pid), "netprobe: kill DHCP");
            os::println!("netprobe: DHCP kill accepted");
            loop {
                if let Some(code) = os::require(os::runtime::wait_poll(pid), "netprobe: reap DHCP")
                {
                    check(code == 137, "DHCP killed exit status");
                    break;
                }
                check(
                    os::monotonic_ms().unwrap() - start < 250,
                    "DHCP cancellation not prompt",
                );
                os::require(os::thread::sleep_ms(1), "netprobe: cancellation wait");
            }
            let elapsed = os::monotonic_ms().unwrap() - start;
            os::require(os::thread::sleep_ms(100), "netprobe: late ACK wait");
            let after = os::require(os::network_info(), "netprobe: cancelled info");
            let current = os::require(os::network_lease(), "netprobe: cancelled lease");
            check(
                (after.address, after.netmask, after.gateway, after.dns)
                    == (before.address, before.netmask, before.gateway, before.dns),
                "cancelled config changed",
            );
            check(
                (
                    current.state,
                    current.expires_ms,
                    current.renew_ms,
                    current.rebind_ms,
                    current.server,
                    current.error,
                ) == (
                    lease.state,
                    lease.expires_ms,
                    lease.renew_ms,
                    lease.rebind_ms,
                    lease.server,
                    lease.error,
                ),
                "cancelled lease changed",
            );
            check(
                os::runtime::kill(pid) == Err(os::NO_PROCESS),
                "cancelled PID still live",
            );
            check(
                os::runtime::memory_info().unwrap().free_frames == frames,
                "DHCP frames leaked",
            );
            let socket = os::require(os::Socket::new(os::UDP), "netprobe: config busy leak");
            os::require(socket.close(), "netprobe: cancellation close");
            os::println!("netprobe: DHCP cancellation reaped in {} ms; state and frames unchanged, no busy leak", elapsed);
            return 0;
        }
        Some("transaction") => {
            let child = os::require(os::spawn("ip dhcp 1200"), "netprobe: DHCP child");
            os::require(os::thread::sleep_ms(200), "netprobe: transaction wait");
            check(
                matches!(os::Socket::new(os::UDP), Err(os::BUSY)),
                "socket raced config",
            );
            let config = os::NetworkConfig {
                mode: os::NETWORK_DHCP,
                timeout_ms: 100,
                ..os::NetworkConfig::default()
            };
            check(
                os::network_config(&config) == Err(os::BUSY),
                "parallel config accepted",
            );
            check(
                matches!(os::ping([10, 0, 2, 2], 1, 100), Err(os::BUSY)),
                "ping raced config",
            );
            let echo = os::require(
                os::spawn("echo independent-job"),
                "netprobe: independent child",
            );
            check(
                os::require(os::wait(echo), "netprobe: independent wait") == 0,
                "job progress",
            );
            check(
                os::require(os::wait(child), "netprobe: DHCP wait") == 1,
                "DHCP timeout status",
            );
            let socket = os::require(os::Socket::new(os::UDP), "netprobe: config guard released");
            os::require(socket.close(), "netprobe: close");
            os::println!("netprobe: serialized config and independent jobs OK");
            return 0;
        }
        Some("rebind") => {
            let lease = os::require(os::network_lease(), "netprobe: rebind lease");
            let now = os::require(os::monotonic_ms(), "netprobe: rebind clock");
            os::require(
                os::thread::sleep_ms(lease.rebind_ms.saturating_sub(now) + 25),
                "netprobe: T2 wait",
            );
            os::println!("netprobe: rebind deadline reached");
            return 0;
        }
        Some("diagnostics-child") => {
            check(
                os::socket_diagnostic(0, true).unwrap().is_some(),
                "root all diagnostics",
            );
            os::require(
                os::control::set_identity(1000, 1000),
                "netprobe: drop identity",
            );
            check(
                os::socket_diagnostic(0, false).unwrap().is_none(),
                "foreign diagnostics",
            );
            check(
                matches!(os::socket_diagnostic(0, true), Err(os::PERMISSION)),
                "all diagnostics authorization",
            );
            check(
                os::network_config(&os::NetworkConfig::default()) == Err(os::PERMISSION),
                "network authorization",
            );
            check(
                os::link_set(false) == Err(os::PERMISSION)
                    && os::address_clear() == Err(os::PERMISSION)
                    && os::route_change(os::NETWORK_FLUSH, &os::RouteEntry::default())
                        == Err(os::PERMISSION)
                    && os::neighbor_change(os::NETWORK_FLUSH, &os::ArpEntry::default())
                        == Err(os::PERMISSION),
                "configuration authorization",
            );
            os::println!("netprobe: diagnostics authorization OK");
            return 0;
        }
        Some("config") => {
            let receiver = os::require(os::Socket::new(os::UDP), "netprobe: config socket");
            let sender = os::require(os::Socket::new(os::UDP), "netprobe: sender");
            let local = os::require(os::network_info(), "netprobe: info").address;
            let peer = os::SocketAddress::new(local, 40000);
            os::require(receiver.bind(peer), "netprobe: bind");
            os::require(sender.send_to(peer, b"queued", 1000), "netprobe: loopback");
            let diag = os::socket_diagnostic(0, false).unwrap().unwrap();
            check(
                diag.handle == receiver.handle()
                    && diag.local == peer
                    && diag.kind == os::UDP
                    && diag.received_bytes == 6
                    && diag.queued_datagrams == 1,
                "real queued state",
            );
            let request = os::NetworkConfig {
                mode: os::NETWORK_DHCP,
                timeout_ms: 1000,
                ..os::NetworkConfig::default()
            };
            check(
                os::network_config(&request) == Err(os::BUSY),
                "config changed live sockets",
            );
            let renew = os::NetworkConfig {
                mode: os::NETWORK_RENEW,
                ..request
            };
            check(
                os::network_config(&renew) == Err(os::BUSY),
                "renew changed live sockets",
            );
            check(
                os::network_info().unwrap().address == local,
                "busy changed address",
            );
            check(
                os::link_set(false) == Err(os::BUSY)
                    && os::address_clear() == Err(os::BUSY)
                    && os::route_change(os::NETWORK_FLUSH, &os::RouteEntry::default())
                        == Err(os::BUSY)
                    && os::neighbor_change(os::NETWORK_FLUSH, &os::ArpEntry::default())
                        == Err(os::BUSY),
                "configuration changed live sockets",
            );
            check(os::link_up().unwrap(), "busy changed interface state");
            let child = os::require(os::spawn("netprobe diagnostics-child"), "netprobe: child");
            check(
                os::require(os::wait(child), "netprobe: wait") == 0,
                "diagnostic child",
            );
            let mut bytes = [0; 6];
            check(
                receiver.recv(&mut bytes, 1000).unwrap() == 6 && &bytes == b"queued",
                "busy corrupted queue",
            );
            let listener = os::require(os::Socket::new(os::TCP), "netprobe: listener");
            os::require(listener.listen(1), "netprobe: listen");
            let d = os::socket_diagnostic(2, false).unwrap().unwrap();
            check(
                d.handle == listener.handle() && d.state == 3,
                "real listener state",
            );
            check(
                os::network_config(&renew) == Err(os::BUSY),
                "renew changed TCP listener",
            );
            let mut diagnostic = os::SocketDiagnostic::default();
            check(
                unsafe {
                    os::raw_syscall(
                        os::SOCKET_DIAGNOSTICS,
                        0,
                        &mut diagnostic as *mut _ as u64,
                        2,
                        0,
                    )
                } == os::INVALID,
                "diagnostic flags",
            );
            check(
                unsafe { os::raw_syscall(os::SOCKET_DIAGNOSTICS, 0, 1, 0, 0) } == os::INVALID,
                "diagnostic pointer",
            );
            check(
                unsafe { os::raw_syscall(os::NETWORK_CONFIG, 1, 0, 0, 0) } == os::INVALID,
                "config pointer",
            );
            check(
                unsafe { os::raw_syscall(os::ROUTE_CHANGE, os::NETWORK_ADD, 1, 0, 0) }
                    == os::INVALID
                    && unsafe { os::raw_syscall(os::NEIGHBOR_CHANGE, os::NETWORK_ADD, 1, 0, 0) }
                        == os::INVALID
                    && unsafe { os::raw_syscall(os::ROUTE_INFO, 0, 1, 0, 0) } == os::INVALID
                    && unsafe {
                        os::raw_syscall(os::ROUTE_LOOKUP, u32::from_be_bytes(local) as u64, 1, 0, 0)
                    } == os::INVALID
                    && unsafe { os::raw_syscall(os::LINK_SET, 2, 0, 0, 0) } == os::INVALID,
                "configuration pointers and flags",
            );
            os::println!(
                "netprobe: config busy, socket queues, listener and ownership diagnostics OK"
            );
            return 0;
        }
        Some("expiry") => {
            let receiver = os::require(os::Socket::new(os::UDP), "netprobe: expiry socket");
            let listener = os::require(os::Socket::new(os::TCP), "netprobe: expiry listener");
            os::require(listener.listen(1), "netprobe: expiry listen");
            let old = os::require(receiver.local_address(), "netprobe: old local");
            os::require(os::thread::sleep_ms(4500), "netprobe: expire wait");
            check(
                os::network_lease().unwrap().state == os::LEASE_EXPIRED,
                "lease did not expire",
            );
            check(
                receiver.recv(&mut [0; 16], 0) == Err(os::NETWORK_DOWN),
                "expired socket lacks error",
            );
            check(
                receiver.local_address().unwrap() == old,
                "expired socket endpoint changed",
            );
            let d = os::socket_diagnostic(0, false).unwrap().unwrap();
            check(
                d.local == old && d.error == os::NETWORK_DOWN && d.state == 5,
                "expired diagnostics",
            );
            check(
                matches!(os::Socket::new(os::UDP), Err(os::NETWORK_DOWN)),
                "expired socket creation",
            );
            check(
                matches!(listener.accept(0), Err(os::NETWORK_DOWN)),
                "expired accept",
            );
            let d = os::socket_diagnostic(1, false).unwrap().unwrap();
            check(
                d.handle == listener.handle() && d.state == 5 && d.error == os::NETWORK_DOWN,
                "expired TCP listener diagnostics",
            );
            os::println!("netprobe: expiry disables sockets without endpoint corruption OK");
            return 0;
        }
        Some("server") => return serverprobe::main(args),
        Some("foreign") => {
            let handle = args
                .next()
                .expect("handle")
                .parse::<u64>()
                .expect("numeric handle");
            let result = unsafe { os::raw_syscall(os::SOCKET_CLOSE, handle, 0, 0, 0) };
            check(result == os::BAD_SOCKET, "foreign socket accepted");
            return 0;
        }
        Some("leak") => {
            for _ in 0..16 {
                core::mem::forget(os::require(os::Socket::new(os::UDP), "netprobe: leak"));
            }
            os::exit(0);
        }
        Some(port) => {
            let port = port.parse::<u16>().expect("TCP fixture port");
            let socket = os::require(os::Socket::new(os::TCP), "netprobe: TCP socket");
            os::require(
                socket.connect(os::SocketAddress::new([10, 0, 2, 2], port), 5000),
                "netprobe: connect",
            );
            let diagnostic = os::socket_diagnostic(0, false).unwrap().unwrap();
            check(
                diagnostic.handle == socket.handle()
                    && diagnostic.kind == os::TCP
                    && diagnostic.state == 2
                    && diagnostic.peer == os::SocketAddress::new([10, 0, 2, 2], port),
                "established connection diagnostics",
            );
            let payload = [0x5a; 3072];
            os::require(
                socket.send_all(&(payload.len() as u32).to_be_bytes(), 5000),
                "netprobe: length",
            );
            os::require(socket.send_all(&payload, 5000), "netprobe: bulk send");
            let mut response = [0; 3072];
            os::require(
                socket.recv_exact(&mut response, 5000),
                "netprobe: bulk receive",
            );
            check(response == payload, "TCP segmentation/reassembly");
            check(
                os::require(socket.recv(&mut response, 5000), "netprobe: EOF") == 0,
                "missing TCP EOF",
            );
            os::require(socket.close(), "netprobe: TCP close");
            os::println!("netprobe: TCP bulk data, partial reads and EOF OK");
            return 0;
        }
        None => {}
    }
    {
        let receiver = os::require(os::Socket::new(os::UDP), "netprobe: UDP receiver");
        let sender = os::require(os::Socket::new(os::UDP), "netprobe: UDP sender");
        let address = os::SocketAddress::new([10, 0, 2, 15], 40000);
        os::require(receiver.bind(address), "netprobe: bind");
        check(
            sender.bind(address) == Err(os::ADDRESS_IN_USE),
            "duplicate bind",
        );
        check(
            receiver.recv(&mut [0; 16], 0) == Err(os::WOULD_BLOCK),
            "nonblocking receive",
        );
        check(
            receiver.recv(&mut [0; 16], 20) == Err(os::TIMED_OUT),
            "receive timeout",
        );
        let payload = [0x5a; os::MAX_DATAGRAM];
        for bytes in [
            b"first".as_slice(),
            b"".as_slice(),
            payload.as_slice(),
            b"last".as_slice(),
        ] {
            check(
                os::require(sender.send_to(address, bytes, 1000), "netprobe: send") == bytes.len(),
                "UDP length",
            );
        }
        check(
            sender.send_to(address, b"full", 1000) == Err(os::NO_MEMORY),
            "UDP queue bound",
        );
        check(
            receiver.recv(&mut [0; 3], 0) == Err(os::TOO_LARGE),
            "datagram truncation",
        );
        let mut bad = os::SocketIo {
            peer: os::SocketAddress::default(),
            buffer: 0x400000,
            length: 16,
            timeout_ms: 0,
        };
        check(
            unsafe {
                os::raw_syscall(
                    os::SOCKET_RECV,
                    receiver.handle(),
                    &mut bad as *mut _ as u64,
                    0,
                    0,
                )
            } == os::INVALID,
            "read-only receive buffer",
        );
        let mut output = [0; os::MAX_DATAGRAM];
        check(
            os::require(receiver.recv(&mut output, 0), "netprobe: first") == 5
                && &output[..5] == b"first",
            "failed receive consumed data",
        );
        check(
            os::require(receiver.recv(&mut output, 0), "netprobe: empty datagram") == 0,
            "empty UDP datagram",
        );
        check(
            os::require(receiver.recv(&mut output, 0), "netprobe: maximum datagram")
                == payload.len()
                && output == payload,
            "maximum UDP payload",
        );
        check(
            os::require(receiver.recv(&mut output, 0), "netprobe: final datagram") == 4
                && &output[..4] == b"last",
            "UDP ordering",
        );
        let handle = sender.handle();
        let mut command = [0; 64];
        let prefix = b"netprobe foreign ";
        command[..prefix.len()].copy_from_slice(prefix);
        let mut digits = [0; 20];
        let mut offset = digits.len();
        let mut number = handle;
        loop {
            offset -= 1;
            digits[offset] = b'0' + (number % 10) as u8;
            number /= 10;
            if number == 0 {
                break;
            }
        }
        let end = prefix.len() + digits.len() - offset;
        command[prefix.len()..end].copy_from_slice(&digits[offset..]);
        let child = os::require(
            os::spawn(core::str::from_utf8(&command[..end]).expect("ASCII command")),
            "netprobe: child",
        );
        check(
            os::require(os::wait(child), "netprobe: wait") == 0,
            "socket ownership",
        );
        os::require(sender.close(), "netprobe: close");
        check(
            unsafe { os::raw_syscall(os::SOCKET_CLOSE, handle, 0, 0, 0) } == os::BAD_SOCKET,
            "stale handle",
        );
    }
    let child = os::require(os::spawn("netprobe leak"), "netprobe: leaking child");
    check(
        os::require(os::wait(child), "netprobe: wait leaking child") == 0,
        "child socket allocation",
    );
    let mut sockets = [const { None }; 16];
    for socket in &mut sockets {
        *socket = Some(os::require(
            os::Socket::new(os::UDP),
            "netprobe: reclaimed socket",
        ));
    }
    check(
        matches!(os::Socket::new(os::UDP), Err(os::NO_MEMORY)),
        "socket table bound",
    );
    drop(sockets);
    os::println!(
        "netprobe: UDP boundaries, timeouts, ownership, stale handles and exit cleanup OK"
    );
    0
}
