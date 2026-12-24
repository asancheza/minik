#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);

fn main() -> i32 {
    let mut buffer = [0; os::MAX_ARGS];
    let args = os::require(os::args(&mut buffer), "tcp: args");
    let mut parts = args.split_whitespace().skip(1);
    if args.split_whitespace().nth(1) == Some("--listen") {
        parts.next();
        return serve(parts);
    }
    let (Some(host), Some(port), Some(text)) = (parts.next(), parts.next(), parts.next()) else {
        os::println!("usage: tcp HOST PORT TEXT | tcp --listen PORT [COUNT]");
        return 1;
    };
    let port = os::require(port.parse::<u16>().map_err(|_| os::INVALID), "tcp: port");
    let peer = os::SocketAddress::new(os::require(os::dns::resolve(host), "tcp: resolve").0, port);
    let text = &args[text.as_ptr() as usize - args.as_ptr() as usize..];
    let socket = os::require(os::Socket::new(os::TCP), "tcp: socket");
    os::require(socket.connect(peer, 3000), "tcp: connect");
    os::println!("TCP connected to {}:{}", os::Ipv4(peer.address), port);
    os::require(socket.send_all(text.as_bytes(), 3000), "tcp: send");
    let mut reply = [0; os::SOCKET_BUFFER];
    loop {
        let length = os::require(socket.recv(&mut reply, 3000), "tcp: receive");
        if length == 0 {
            break;
        }
        os::require(os::write(&reply[..length]), "tcp: output");
    }
    os::println!();
    os::require(socket.close(), "tcp: close");
    os::println!("TCP closed");
    0
}

fn serve<'a>(mut parts: impl Iterator<Item = &'a str>) -> i32 {
    let port = os::require(
        parts
            .next()
            .unwrap_or("")
            .parse::<u16>()
            .map_err(|_| os::INVALID),
        "tcp: port",
    );
    let count = os::require(
        parts
            .next()
            .unwrap_or("1")
            .parse::<usize>()
            .map_err(|_| os::INVALID),
        "tcp: count",
    );
    if count == 0 || count > 100 || parts.next().is_some() {
        os::fail("tcp: count must be 1..100", os::INVALID);
    }
    let listener = os::require(os::Socket::new(os::TCP), "tcp: socket");
    os::require(
        listener.bind(os::SocketAddress::new([0; 4], port)),
        "tcp: bind",
    );
    os::require(listener.listen(os::MAX_BACKLOG), "tcp: listen");
    os::println!(
        "TCP listening on 10.0.2.15:{} ({} connections)",
        port,
        count
    );
    let mut buffer = [0; os::SOCKET_BUFFER];
    for _ in 0..count {
        let (stream, peer) = os::require(listener.accept(5000), "tcp: accept");
        os::println!("TCP accepted {}:{}", os::Ipv4(peer.address), peer.port);
        loop {
            let length = os::require(stream.recv(&mut buffer, 5000), "tcp: receive");
            if length == 0 {
                break;
            }
            os::require(stream.send_all(&buffer[..length], 5000), "tcp: echo");
        }
        os::require(stream.close(), "tcp: stream close");
    }
    os::require(listener.close(), "tcp: listener close");
    os::println!("TCP server closed");
    0
}
