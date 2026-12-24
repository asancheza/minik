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
