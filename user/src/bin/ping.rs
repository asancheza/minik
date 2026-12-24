#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);

fn main() -> i32 {
    let mut buffer = [0; os::MAX_ARGS];
    let args = os::require(os::args(&mut buffer), "ping: args");
    let mut parts = args.split_whitespace().skip(1);
    let destination = match parts.next() {
        Some(text) => os::require(os::Ipv4::parse(text), "ping: numeric IPv4 required"),
        None => os::Ipv4(os::require(os::network_info(), "ping").gateway),
    };
    let count = match parts.next() {
        Some(text) => match text.parse::<u16>() {
            Ok(value) if (1..=100).contains(&value) => value,
            _ => {
                os::println!("usage: ping [IPv4] [COUNT: 1..100]");
                return 1;
            }
        },
        None => 4,
    };
    if parts.next().is_some() {
        os::println!("usage: ping [IPv4] [COUNT: 1..100]");
        return 1;
    }
    os::println!("PING {}: 32 data bytes", destination);
    let mut received = 0;
    for sequence in 1..=count {
        match os::ping(destination.0, sequence, 1000) {
            Ok(reply) => {
                received += 1;
                os::println!(
                    "{} bytes from {}: seq={} ttl={} time={} ms",
                    reply.bytes,
                    os::Ipv4(reply.address),
                    reply.sequence,
                    reply.ttl,
                    reply.elapsed_ms
                );
            }
            Err(error @ (os::TIMED_OUT | os::HOST_UNREACHABLE | os::TTL_EXPIRED)) => {
                os::println!("ping: seq={}: {}", sequence, os::error_message(error));
            }
            Err(error) => os::fail("ping", error),
        }
    }
    os::println!(
        "{} transmitted, {} received, {} lost",
        count,
        received,
        count - received
    );
    if received == 0 {
        1
    } else {
        0
    }
}
