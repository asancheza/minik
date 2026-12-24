#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);

fn main() -> i32 {
    let mut buffer = [0; os::MAX_ARGS];
    let args = os::require(os::args(&mut buffer), "tcp: args");
    let mut parts = args.split_whitespace().skip(1);
    let (Some(host), Some(port), Some(text)) = (parts.next(), parts.next(), parts.next()) else {
        os::println!("usage: tcp HOST PORT TEXT");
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
