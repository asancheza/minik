#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);

fn main() -> i32 {
    let mut buffer = [0; os::MAX_ARGS];
    let args = os::require(os::args(&mut buffer), "nslookup: args");
    let mut parts = args.split_whitespace().skip(1);
    let Some(host) = parts.next() else {
        os::println!("usage: nslookup NAME [DNS_IPV4 [PORT]]");
        return 1;
    };
    let server = match parts.next() {
        Some(text) => os::require(os::Ipv4::parse(text), "nslookup: server").0,
        None => os::require(os::network_info(), "nslookup").dns,
    };
    let port = match parts.next() {
        Some(text) => os::require(
            text.parse::<u16>().map_err(|_| os::INVALID),
            "nslookup: port",
        ),
        None => 53,
    };
    if port == 0 || parts.next().is_some() {
        os::println!("usage: nslookup NAME [DNS_IPV4 [PORT]]");
        return 1;
    }
    let address = os::require(
        os::dns::resolve_at(host, os::SocketAddress::new(server, port)),
        "nslookup",
    );
    os::println!("Server: {}:{}", os::Ipv4(server), port);
    os::println!("Name: {}", host);
    os::println!("Address: {}", address);
    0
}
