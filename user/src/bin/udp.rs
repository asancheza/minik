#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);

fn main() -> i32 {
    let mut buffer = [0; os::MAX_ARGS];
    let args = os::require(os::args(&mut buffer), "udp: args");
    let mut parts = args.split_whitespace().skip(1);
    let (Some(host), Some(port), Some(text)) = (parts.next(), parts.next(), parts.next()) else {
        os::println!("usage: udp HOST PORT TEXT");
        return 1;
    };
    let port = os::require(port.parse::<u16>().map_err(|_| os::INVALID), "udp: port");
    let peer = os::SocketAddress::new(os::require(os::dns::resolve(host), "udp: resolve").0, port);
    let text = &args[text.as_ptr() as usize - args.as_ptr() as usize..];
    let socket = os::require(os::Socket::new(os::UDP), "udp: socket");
    os::require(socket.connect(peer, 1000), "udp: connect");
    os::require(socket.send(text.as_bytes(), 1000), "udp: send");
    let mut reply = [0; os::MAX_DATAGRAM];
    let (length, source) = os::require(socket.recv_from(&mut reply, 2000), "udp: receive");
    os::println!(
        "UDP {} bytes from {}:{}",
        length,
        os::Ipv4(source.address),
        source.port
    );
    os::require(os::write(&reply[..length]), "udp: output");
    os::println!();
    os::require(socket.close(), "udp: close");
    0
}
