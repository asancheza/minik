#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);

fn main() -> i32 {
    match run() {
        Ok(code) => code,
        Err(error) => {
            os::eprintln!("traceroute: {} ({})", os::error_message(error), error);
            1
        }
    }
}

fn run() -> os::Result<i32> {
    let argv = os::argv()?;
    let mut args = argv.iter().skip(1);
    let mut host = None;
    let (mut hops, mut probes, mut wait) = (30u8, 1u16, 1000u64);
    let mut first = 1u8;
    while let Some(arg) = args.next() {
        match arg {
            "--help" | "-h" => {
                os::println!(                "usage: traceroute [-n] [-f FIRST_HOP] [-m HOPS] [-q PROBES] [-w MILLISECONDS] HOST");
                os::println!(
                    "Native ICMP echo with increasing IPv4 TTL; numeric correlated router replies."
                );
                os::println!("Defaults: 30 hops, one probe per hop, 1000 ms wait. Ranges: 1..64, 1..3, 1..5000.");
                return Ok(0);
            }
            "-n" => {}
            "-f" => {
                first = args
                    .next()
                    .ok_or(os::INVALID)?
                    .parse()
                    .map_err(|_| os::INVALID)?
            }
            "-m" => {
                hops = args
                    .next()
                    .ok_or(os::INVALID)?
                    .parse()
                    .map_err(|_| os::INVALID)?
            }
            "-q" => {
                probes = args
                    .next()
                    .ok_or(os::INVALID)?
                    .parse()
                    .map_err(|_| os::INVALID)?
            }
            "-w" => {
                wait = args
                    .next()
                    .ok_or(os::INVALID)?
                    .parse()
                    .map_err(|_| os::INVALID)?
            }
            value if host.is_none() && !value.starts_with('-') => host = Some(value),
            _ => return Err(os::INVALID),
        }
    }
    if !(1..=64).contains(&hops)
        || first == 0
        || first > hops
        || !(1..=3).contains(&probes)
        || !(1..=5000).contains(&wait)
    {
        return Err(os::INVALID);
    }
    let host = host.ok_or(os::INVALID)?;
    let address = os::dns::resolve(host)?.0;
    os::println!(
        "traceroute to {} ({}), {} hops max, ICMP echo",
        host,
        os::Ipv4(address),
        hops
    );
    let mut sequence = 0;
    for ttl in first..=hops {
        os::print!("{:2}", ttl);
        let (mut reached, mut unreachable) = (false, false);
        for _ in 0..probes {
            sequence += 1;
            match os::trace_probe(address, ttl, sequence, wait) {
                Ok(response) => {
                    os::print!(
                        "  {}  {} ms",
                        os::Ipv4(response.reply.address),
                        response.reply.elapsed_ms
                    );
                    if response.kind == 0 {
                        reached = true;
                    } else if response.kind == 3 {
                        os::print!(" !unreachable({})", response.code);
                        unreachable = true;
                    } else if response.code != 0 {
                        os::print!(" !icmp({},{})", response.kind, response.code);
                        unreachable = true;
                    }
                }
                Err(os::TIMED_OUT) => os::print!("  *"),
                Err(error) => {
                    os::println!();
                    return Err(error);
                }
            }
        }
        os::println!();
        if reached {
            return Ok(0);
        }
        if unreachable {
            return Ok(1);
        }
    }
    os::eprintln!("traceroute: destination not reached within {} hops", hops);
    Ok(1)
}
