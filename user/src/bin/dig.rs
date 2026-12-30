#![no_std]
#![no_main]
use core::fmt::Write;
use minik_user as os;
os::entry!(main);

fn main() -> i32 {
    match run() {
        Ok(code) => code,
        Err(error) => {
            os::eprintln!("dig: {} ({})", os::error_message(error), error);
            1
        }
    }
}

fn run() -> os::Result<i32> {
    let argv = os::argv()?;
    let mut args = argv.iter().skip(1);
    let mut host = None;
    let mut reverse = os::buffer::Buffer::<253>::default();
    let mut kind = 1;
    let mut server = os::network_info()?.dns;
    let mut port = 53;
    let mut tcp = false;
    while let Some(arg) = args.next() {
        match arg {
            "--help" | "-h" => {
                os::println!("usage: dig [@DNS_IPV4] NAME [A|AAAA|MX|TXT|NS|SOA|PTR|CNAME|SRV|CAA] [-p PORT] [+tcp]");
                os::println!("       dig -x IPV4 [@DNS_IPV4] [-p PORT]");
                os::println!("Native DNS over IPv4; answer/authority/additional records, TTL and RCODE. No DNSSEC validation.");
                return Ok(0);
            }
            "+tcp" => tcp = true,
            "-p" => {
                port = args
                    .next()
                    .ok_or(os::INVALID)?
                    .parse::<u16>()
                    .map_err(|_| os::INVALID)?;
            }
            "-t" => kind = os::dns::record_type(args.next().ok_or(os::INVALID)?)?,
            "-x" if host.is_none() => {
                let ip = os::Ipv4::parse(args.next().ok_or(os::INVALID)?)?.0;
                write!(
                    reverse,
                    "{}.{}.{}.{}.in-addr.arpa",
                    ip[3], ip[2], ip[1], ip[0]
                )
                .map_err(|_| os::TOO_LARGE)?;
                kind = 12;
            }
            value if value.starts_with('@') => server = os::Ipv4::parse(&value[1..])?.0,
            value if host.is_none() && reverse.bytes().is_empty() => host = Some(value),
            value => kind = os::dns::record_type(value)?,
        }
    }
    let host = host
        .or_else(|| (!reverse.bytes().is_empty()).then_some(reverse.text()))
        .ok_or(os::INVALID)?;
    let response = os::dns::query_records(host, kind, os::SocketAddress::new(server, port), tcp)?;
    let status = match response.rcode() {
        0 => "NOERROR",
        1 => "FORMERR",
        2 => "SERVFAIL",
        3 => "NXDOMAIN",
        4 => "NOTIMP",
        5 => "REFUSED",
        _ => "OTHER",
    };
    os::println!(
        ";; SERVER: {}#{} ({})",
        os::Ipv4(server),
        port,
        if response.tcp { "TCP" } else { "UDP" }
    );
    os::println!(
        ";; status: {} ({}), flags: 0x{:04x}, {} bytes, {} ms",
        status,
        response.rcode(),
        response.flags(),
        response.size(),
        response.elapsed_ms
    );
    os::println!(";; QUESTION: {} IN {}", host, os::dns::type_name(kind));
    response.records(|record| {
        os::println!(
            "{} {} {} {} {} {}",
            record.section,
            record.owner.text(),
            record.ttl,
            if record.class == 1 { "IN" } else { "OTHER" },
            os::dns::type_name(record.kind),
            record.value.text()
        );
        Ok(())
    })?;
    Ok(if response.rcode() == 0 { 0 } else { 3 })
}
