#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);

fn main() -> i32 {
    let mut buffer = [0; os::MAX_ARGS];
    let args = os::require(os::args(&mut buffer), "ip: args");
    let mut parts = args.split_whitespace().skip(1);
    match parts.next() {
        Some("dhcp" | "renew") => {
            let renew = args.split_whitespace().nth(1) == Some("renew");
            let timeout = match parts.next() {
                None => 5000,
                Some(value) => match value.parse::<u64>() {
                    Ok(value) if (1..=5000).contains(&value) => value,
                    _ => return usage(),
                },
            };
            if parts.next().is_some() {
                return usage();
            }
            os::require(
                os::network_config(&os::NetworkConfig {
                    mode: if renew {
                        os::NETWORK_RENEW
                    } else {
                        os::NETWORK_DHCP
                    },
                    timeout_ms: timeout,
                    ..os::NetworkConfig::default()
                }),
                "ip: DHCP",
            );
        }
        Some("static") if parts.next().is_none() => {
            os::require(
                os::network_config(&os::NetworkConfig {
                    mode: os::NETWORK_STATIC,
                    timeout_ms: 0,
                    address: [10, 0, 2, 15],
                    netmask: [255, 255, 255, 0],
                    gateway: [10, 0, 2, 2],
                    dns: [10, 0, 2, 3],
                }),
                "ip: static",
            );
        }
        Some("sockets") => {
            let all = match parts.next() {
                None => false,
                Some("--all") => true,
                _ => return usage(),
            };
            if parts.next().is_some() {
                return usage();
            }
            os::println!("PID HANDLE PROTO LOCAL PEER STATE RX UDPQ UNACK ERROR");
            for index in 0..16 {
                let Some(s) = os::require(os::socket_diagnostic(index, all), "ip: sockets") else {
                    break;
                };
                let state = match s.state {
                    0 => "unconnected",
                    1 => "connecting",
                    2 => "connected",
                    3 => "listening",
                    4 => "closing",
                    _ => "error",
                };
                os::println!(
                    "{} {} {} {}:{} {}:{} {} {} {} {} {}",
                    s.owner,
                    s.handle,
                    if s.kind == os::TCP { "TCP" } else { "UDP" },
                    os::Ipv4(s.local.address),
                    s.local.port,
                    os::Ipv4(s.peer.address),
                    s.peer.port,
                    state,
                    s.received_bytes,
                    s.queued_datagrams,
                    s.unacknowledged_bytes,
                    s.error
                );
            }
            return 0;
        }
        None => {}
        _ => return usage(),
    }
    let info = os::require(os::network_info(), "ip");
    os::println!("eth0: RTL8139 mtu 1500");
    os::println!("  ether {}", os::MacAddress(info.mac));
    os::println!(
        "  inet {}/{} netmask {}",
        os::Ipv4(info.address),
        u32::from_be_bytes(info.netmask).count_ones(),
        os::Ipv4(info.netmask)
    );
    os::println!("  gateway {}", os::Ipv4(info.gateway));
    os::println!("  dns {}", os::Ipv4(info.dns));
    let lease = os::require(os::network_lease(), "ip: lease");
    let state = match lease.state {
        os::LEASE_STATIC => "static",
        os::LEASE_BOUND => "bound",
        _ => "expired",
    };
    os::println!(
        "  configuration={} server={} renew={} rebind={} expires={} error={}",
        state,
        os::Ipv4(lease.server),
        lease.renew_ms,
        lease.rebind_ms,
        lease.expires_ms,
        lease.error
    );
    os::println!(
        "  RX packets={} TX packets={} dropped={}",
        info.received,
        info.transmitted,
        info.dropped
    );
    0
}

fn usage() -> i32 {
    os::eprintln!("usage: ip [dhcp|renew [1..5000 ms]|static|sockets [--all]]");
    os::eprintln!("DHCP/static require UID 0 and no open sockets or pending pings.");
    os::eprintln!("Static restores QEMU defaults. Renew explicitly before lease expiry.");
    os::eprintln!("Sockets are process-owned; --all requires UID 0.");
    2
}
