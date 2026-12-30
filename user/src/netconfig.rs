//! Shared native configuration frontends for the single IPv4 interface.
use crate as os;
use os::{ArpEntry, Ipv4, NetworkConfig, Result, RouteEntry, INVALID};

fn run(name: &str, execute: fn(&[&str]) -> Result<()>) -> i32 {
    let result = (|| {
        let args = os::argv()?;
        let mut parts = [""; os::MAX_ARGC];
        let mut count = 0;
        for value in args.iter().skip(1) {
            parts[count] = value;
            count += 1;
        }
        execute(&parts[..count])
    })();
    match result {
        Ok(()) => 0,
        Err(error) => {
            os::eprintln!("{}: {} ({})", name, os::error_message(error), error);
            if error == INVALID {
                os::eprintln!("{}: use --help for supported syntax", name);
            }
            1
        }
    }
}

pub fn ip() -> i32 {
    run("ip", ip_command)
}
pub fn ifconfig() -> i32 {
    run("ifconfig", ifconfig_command)
}
pub fn route() -> i32 {
    run("route", route_command)
}
pub fn arp() -> i32 {
    run("arp", arp_command)
}

fn device(args: &[&str]) -> Result<()> {
    match args {
        [] | ["eth0"] | ["dev", "eth0"] => Ok(()),
        _ => Err(INVALID),
    }
}

fn mask(prefix: u64) -> Result<[u8; 4]> {
    if prefix > 32 {
        return Err(INVALID);
    }
    Ok(if prefix == 0 {
        0u32
    } else {
        u32::MAX << (32 - prefix)
    }
    .to_be_bytes())
}

fn prefix(netmask: [u8; 4]) -> Result<u64> {
    let value = u32::from_be_bytes(netmask);
    if (!value) & (!value).wrapping_add(1) != 0 {
        return Err(INVALID);
    }
    Ok(u64::from(value.count_ones()))
}

fn cidr(text: &str, default: u64) -> Result<([u8; 4], u64)> {
    if text == "default" {
        return Ok(([0; 4], 0));
    }
    let (address, bits) = match text.split_once('/') {
        Some((address, bits)) => (address, bits.parse::<u64>().map_err(|_| INVALID)?),
        None => (text, default),
    };
    mask(bits)?;
    Ok((Ipv4::parse(address)?.0, bits))
}

fn static_config() -> Result<NetworkConfig> {
    let info = os::network_info()?;
    Ok(NetworkConfig {
        mode: os::NETWORK_STATIC,
        timeout_ms: 0,
        address: info.address,
        netmask: info.netmask,
        gateway: info.gateway,
        dns: info.dns,
    })
}

fn set_address(text: &str, netmask: Option<&str>, add: bool) -> Result<()> {
    let mut config = static_config()?;
    if add && config.address != [0; 4] {
        return Err(os::EXISTS);
    }
    let default = if config.address == [0; 4] {
        24
    } else {
        prefix(config.netmask)?
    };
    let (address, bits) = cidr(text, default)?;
    if bits == 0 {
        return Err(INVALID);
    }
    config.address = address;
    config.netmask = if let Some(value) = netmask {
        let mask = Ipv4::parse(value)?.0;
        if text.contains('/') && prefix(mask)? != bits {
            return Err(INVALID);
        }
        mask
    } else {
        mask(bits)?
    };
    let network = u32::from_be_bytes(config.address) & u32::from_be_bytes(config.netmask);
    let gateway = u32::from_be_bytes(config.gateway);
    if gateway & u32::from_be_bytes(config.netmask) != network || config.gateway == address {
        config.gateway = [0; 4];
    }
    os::network_config(&config)
}

fn show_link() -> Result<()> {
    let info = os::network_info()?;
    os::println!(
        "1: eth0: <{}> mtu 1500 state {}",
        if os::link_up()? {
            "BROADCAST,UP"
        } else {
            "BROADCAST"
        },
        if os::link_up()? { "UP" } else { "DOWN" }
    );
    os::println!(
        "    link/ether {} brd ff:ff:ff:ff:ff:ff",
        os::MacAddress(info.mac)
    );
    Ok(())
}

fn show_address() -> Result<()> {
    show_link()?;
    let info = os::network_info()?;
    if info.address != [0; 4] {
        os::println!(
            "    inet {}/{} scope global eth0",
            Ipv4(info.address),
            prefix(info.netmask)?
        );
    }
    Ok(())
}

fn show_summary() -> Result<()> {
    show_address()?;
    let info = os::network_info()?;
    let lease = os::network_lease()?;
    os::println!("  gateway {}", Ipv4(info.gateway));
    os::println!("  dns {}", Ipv4(info.dns));
    os::println!(
        "  configuration={} server={} renew={} rebind={} expires={} error={}",
        match lease.state {
            os::LEASE_STATIC => "static",
            os::LEASE_BOUND => "bound",
            _ => "expired",
        },
        Ipv4(lease.server),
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
    Ok(())
}

fn show_routes(legacy: bool) -> Result<()> {
    if legacy {
        os::println!("Kernel IP routing table");
        os::println!("Destination Gateway Genmask Flags Metric Iface");
    }
    for index in 0..10 {
        let Some(entry) = os::route_entry(index)? else {
            break;
        };
        if legacy {
            let flags = match (entry.gateway != [0; 4], entry.prefix == 32) {
                (true, true) => "UGH",
                (true, false) => "UG",
                (false, true) => "UH",
                (false, false) => "U",
            };
            os::println!(
                "{} {} {} {} {} eth0",
                Ipv4(entry.destination),
                Ipv4(entry.gateway),
                Ipv4(mask(entry.prefix)?),
                flags,
                entry.metric
            );
        } else {
            print_route(&entry);
        }
    }
    Ok(())
}

fn print_route(entry: &RouteEntry) {
    if entry.prefix == 0 {
        os::print!("default");
    } else {
        os::print!("{}/{}", Ipv4(entry.destination), entry.prefix);
    }
    if entry.gateway != [0; 4] {
        os::print!(" via {}", Ipv4(entry.gateway));
    }
    os::println!(
        " dev eth0 proto {} scope {} metric {}",
        if entry.flags == os::ROUTE_CONNECTED {
            "kernel"
        } else {
            "static"
        },
        if entry.gateway == [0; 4] {
            "link"
        } else {
            "global"
        },
        entry.metric
    );
}

fn change_route(action: &str, args: &[&str]) -> Result<()> {
    if action == "flush" {
        device(args)?;
        return os::route_change(os::NETWORK_FLUSH, &RouteEntry::default());
    }
    let (destination, bits) = cidr(args.first().ok_or(INVALID)?, 32)?;
    let mut entry = RouteEntry {
        destination,
        prefix: bits,
        ..RouteEntry::default()
    };
    let (mut gateway, mut dev, mut metric) = (false, false, false);
    let mut parts = args[1..].iter();
    while let Some(&key) = parts.next() {
        let value = *parts.next().ok_or(INVALID)?;
        match key {
            "via" if !gateway => {
                entry.gateway = Ipv4::parse(value)?.0;
                gateway = true;
            }
            "dev" if !dev && value == "eth0" => dev = true,
            "metric" if !metric => {
                entry.metric = value.parse().map_err(|_| INVALID)?;
                metric = true;
            }
            _ => return Err(INVALID),
        }
    }
    if action == "del" && metric {
        return Err(INVALID);
    }
    os::route_change(operation(action)?, &entry)
}

fn operation(action: &str) -> Result<u64> {
    match action {
        "add" => Ok(os::NETWORK_ADD),
        "replace" => Ok(os::NETWORK_REPLACE),
        "del" => Ok(os::NETWORK_DELETE),
        _ => Err(INVALID),
    }
}

fn mac(text: &str) -> Result<[u8; 6]> {
    let mut result = [0; 6];
    let mut parts = text.split(':');
    for byte in &mut result {
        let part = parts.next().ok_or(INVALID)?;
        if part.len() != 2 || !part.bytes().all(|value| value.is_ascii_hexdigit()) {
            return Err(INVALID);
        }
        *byte = u8::from_str_radix(part, 16).map_err(|_| INVALID)?;
    }
    if parts.next().is_some() {
        return Err(INVALID);
    }
    Ok(result)
}

fn show_neighbors(legacy: bool, filter: Option<[u8; 4]>) -> Result<()> {
    os::network_info()?;
    if legacy {
        os::println!("Address HWtype HWaddress Flags Iface");
    }
    for index in 0..8 {
        let Some(entry) = os::arp_entry(index)? else {
            break;
        };
        if filter.is_some_and(|address| entry.address != address) {
            continue;
        }
        let permanent = entry.reserved[0] == os::ARP_PERMANENT;
        if legacy {
            os::println!(
                "{} ether {} {} eth0",
                Ipv4(entry.address),
                os::MacAddress(entry.mac),
                if permanent { "CM" } else { "C" }
            );
        } else {
            os::println!(
                "{} dev eth0 lladdr {} {}",
                Ipv4(entry.address),
                os::MacAddress(entry.mac),
                if permanent { "PERMANENT" } else { "REACHABLE" }
            );
        }
    }
    Ok(())
}

fn change_neighbor(action: &str, args: &[&str]) -> Result<()> {
    if action == "flush" {
        device(args)?;
        return os::neighbor_change(os::NETWORK_FLUSH, &ArpEntry::default());
    }
    let mut entry = ArpEntry {
        address: Ipv4::parse(args.first().ok_or(INVALID)?)?.0,
        ..ArpEntry::default()
    };
    let (mut lladdr, mut dev, mut state) = (false, false, false);
    let mut parts = args[1..].iter();
    while let Some(&key) = parts.next() {
        let value = *parts.next().ok_or(INVALID)?;
        match key {
            "lladdr" if !lladdr => {
                entry.mac = mac(value)?;
                lladdr = true;
            }
            "dev" if !dev && value == "eth0" => dev = true,
            "nud" if !state && value == "permanent" => state = true,
            _ => return Err(INVALID),
        }
    }
    if action == "del" && (lladdr || state) || action != "del" && !lladdr {
        return Err(INVALID);
    }
    os::neighbor_change(operation(action)?, &entry)
}

fn ip_command(mut args: &[&str]) -> Result<()> {
    if args.first() == Some(&"-4") {
        args = &args[1..];
    }
    match args {
        ["--help"] | ["-h"] => {
            os::println!("usage: ip [-4] [addr|link|route|neigh] [COMMAND]");
            os::println!(
                "ip addr [show [dev eth0]|add|replace|del ADDRESS/PREFIX dev eth0|flush dev eth0]"
            );
            os::println!("ip link [show [dev eth0]|set [dev] eth0 up|down]");
            os::println!("ip route [show|add|replace|del PREFIX [via IP] [dev eth0] [metric N]|get IP|flush]");
            os::println!("ip neigh [show [dev eth0]|add|replace IP lladdr MAC [nud permanent] dev eth0|del IP dev eth0|flush dev eth0]");
            os::println!("ip dhcp|renew [1..5000 MS]; ip static [ADDRESS/PREFIX [GATEWAY [DNS]]]");
            os::println!("ip sockets [--all]; ip dns [IP]");
            os::println!(
                "One IPv4 address on eth0; changes require root and no active sockets/probes."
            );
            os::println!("Address changes reset manual routes/neighbors; route flush keeps the connected route.");
            Ok(())
        }
        [] => show_summary(),
        ["addr" | "address", rest @ ..] => match rest {
            [] => show_address(),
            ["show", tail @ ..] => {
                device(tail)?;
                show_address()
            }
            ["add" | "replace" | "del", address, tail @ ..] => {
                device(tail)?;
                if rest[0] == "del" {
                    let (address, bits) = cidr(address, 32)?;
                    let info = os::network_info()?;
                    if info.address != address || prefix(info.netmask)? != bits {
                        return Err(os::NOT_FOUND);
                    }
                    os::address_clear()
                } else {
                    set_address(address, None, rest[0] == "add")
                }
            }
            ["flush", tail @ ..] => {
                device(tail)?;
                os::address_clear()
            }
            _ => Err(INVALID),
        },
        ["link", rest @ ..] => match rest {
            [] => show_link(),
            ["show", tail @ ..] => {
                device(tail)?;
                show_link()
            }
            ["set", "dev", "eth0", state] | ["set", "eth0", state] => match *state {
                "up" => os::link_set(true),
                "down" => os::link_set(false),
                _ => Err(INVALID),
            },
            _ => Err(INVALID),
        },
        ["route", rest @ ..] => match rest {
            [] | ["show"] => show_routes(false),
            ["get", address] => {
                let address = Ipv4::parse(address)?.0;
                let entry = os::route_lookup(address)?;
                os::print!("{}", Ipv4(address));
                if entry.gateway != [0; 4] {
                    os::print!(" via {}", Ipv4(entry.gateway));
                }
                os::println!(
                    " dev eth0 src {} metric {}",
                    Ipv4(os::network_info()?.address),
                    entry.metric
                );
                Ok(())
            }
            [action, tail @ ..] => change_route(action, tail),
        },
        ["neigh" | "neighbor", rest @ ..] => match rest {
            [] => show_neighbors(false, None),
            ["show", tail @ ..] => {
                device(tail)?;
                show_neighbors(false, None)
            }
            [action, tail @ ..] => change_neighbor(action, tail),
        },
        ["dhcp" | "renew", tail @ ..] => {
            let timeout = match tail {
                [] => 5000,
                [value] => value.parse::<u64>().map_err(|_| INVALID)?,
                _ => return Err(INVALID),
            };
            if !(1..=5000).contains(&timeout) {
                return Err(INVALID);
            }
            os::network_config(&NetworkConfig {
                mode: if args[0] == "renew" {
                    os::NETWORK_RENEW
                } else {
                    os::NETWORK_DHCP
                },
                timeout_ms: timeout,
                ..NetworkConfig::default()
            })?;
            show_summary()
        }
        ["static"] => {
            os::network_config(&NetworkConfig {
                mode: os::NETWORK_STATIC,
                timeout_ms: 0,
                address: [10, 0, 2, 15],
                netmask: [255, 255, 255, 0],
                gateway: [10, 0, 2, 2],
                dns: [10, 0, 2, 3],
            })?;
            show_summary()
        }
        ["static", address, tail @ ..] if tail.len() <= 2 => {
            let (address, bits) = cidr(address, 24)?;
            let gateway = match tail.first() {
                Some(value) => Ipv4::parse(value)?.0,
                None => [0; 4],
            };
            let dns = match tail.get(1) {
                Some(value) => Ipv4::parse(value)?.0,
                None => [0; 4],
            };
            os::network_config(&NetworkConfig {
                mode: os::NETWORK_STATIC,
                timeout_ms: 0,
                address,
                netmask: mask(bits)?,
                gateway,
                dns,
            })?;
            show_summary()
        }
        ["dns"] => {
            os::println!("{}", Ipv4(os::network_info()?.dns));
            Ok(())
        }
        ["dns", address] => {
            let mut config = static_config()?;
            config.dns = Ipv4::parse(address)?.0;
            os::network_config(&config)
        }
        ["sockets", tail @ ..] => {
            let all = match tail {
                [] => false,
                ["--all"] => true,
                _ => return Err(INVALID),
            };
            os::println!("PID HANDLE PROTO LOCAL PEER STATE RX UDPQ UNACK ERROR");
            for index in 0..16 {
                let Some(s) = os::socket_diagnostic(index, all)? else {
                    break;
                };
                os::println!(
                    "{} {} {} {}:{} {}:{} {} {} {} {} {}",
                    s.owner,
                    s.handle,
                    if s.kind == os::TCP { "TCP" } else { "UDP" },
                    Ipv4(s.local.address),
                    s.local.port,
                    Ipv4(s.peer.address),
                    s.peer.port,
                    match s.state {
                        0 => "unconnected",
                        1 => "connecting",
                        2 => "connected",
                        3 => "listening",
                        4 => "closing",
                        _ => "error",
                    },
                    s.received_bytes,
                    s.queued_datagrams,
                    s.unacknowledged_bytes,
                    s.error
                );
            }
            Ok(())
        }
        _ => Err(INVALID),
    }
}

fn ifconfig_command(args: &[&str]) -> Result<()> {
    match args {
        ["--help"] | ["-h"] => {
            os::println!("usage: ifconfig [-a] [eth0]");
            os::println!("       ifconfig eth0 up|down");
            os::println!("       ifconfig eth0 ADDRESS[/PREFIX] [netmask MASK]");
            os::println!(
                "One IPv4 address; replaces existing address, clears manual routes and neighbors."
            );
            os::println!("Gateway is retained only if still on-link; use route to configure it.");
            Ok(())
        }
        [] | ["-a"] | ["eth0"] | ["-a", "eth0"] => {
            let info = os::network_info()?;
            os::println!(
                "eth0: flags=<BROADCAST{}> mtu 1500",
                if os::link_up()? { ",UP" } else { "" }
            );
            os::println!(
                "    inet {} netmask {}",
                Ipv4(info.address),
                Ipv4(info.netmask)
            );
            os::println!("    ether {} (Ethernet)", os::MacAddress(info.mac));
            os::println!(
                "    RX packets {}  TX packets {}  dropped {}",
                info.received,
                info.transmitted,
                info.dropped
            );
            Ok(())
        }
        ["eth0", "up"] => os::link_set(true),
        ["eth0", "down"] => os::link_set(false),
        ["eth0", "0.0.0.0"] => os::address_clear(),
        ["eth0", address] => set_address(address, None, false),
        ["eth0", address, "netmask", netmask] => set_address(address, Some(netmask), false),
        _ => Err(INVALID),
    }
}

fn route_command(mut args: &[&str]) -> Result<()> {
    if args.first() == Some(&"-n") {
        args = &args[1..];
    }
    match args {
        ["--help"] | ["-h"] => {
            os::println!("usage: route [-n]");
            os::println!("       route add|del default [gw IP] [dev eth0]");
            os::println!("       route add|del [-net|-host] ADDRESS[/PREFIX] [netmask MASK] [gw IP] [metric N] [dev eth0]");
            os::println!(
                "Numeric IPv4 only. Use ip route replace/get/flush for extended operations."
            );
            Ok(())
        }
        [] => show_routes(true),
        [action @ ("add" | "del"), tail @ ..] => {
            let (tail, host) = match tail {
                ["-net", tail @ ..] => (tail, false),
                ["-host", tail @ ..] => (tail, true),
                _ => (tail, false),
            };
            let (address, bits) = cidr(tail.first().ok_or(INVALID)?, 32)?;
            let mut entry = RouteEntry {
                destination: address,
                prefix: bits,
                ..RouteEntry::default()
            };
            let (mut gw, mut dev, mut metric, mut netmask) = (false, false, false, false);
            let mut parts = tail[1..].iter();
            while let Some(&key) = parts.next() {
                let value = *parts.next().ok_or(INVALID)?;
                match key {
                    "gw" if !gw => {
                        entry.gateway = Ipv4::parse(value)?.0;
                        gw = true;
                    }
                    "dev" if !dev && value == "eth0" => dev = true,
                    "metric" if !metric && *action != "del" => {
                        entry.metric = value.parse().map_err(|_| INVALID)?;
                        metric = true;
                    }
                    "netmask" if !netmask && !host && tail[0] != "default" => {
                        let prefix = prefix(Ipv4::parse(value)?.0)?;
                        if tail[0].contains('/') && prefix != bits {
                            return Err(INVALID);
                        }
                        entry.prefix = prefix;
                        netmask = true;
                    }
                    _ => return Err(INVALID),
                }
            }
            if host && entry.prefix != 32 {
                return Err(INVALID);
            }
            os::route_change(operation(action)?, &entry)
        }
        _ => Err(INVALID),
    }
}

fn arp_command(args: &[&str]) -> Result<()> {
    match args {
        ["--help"] | ["-h"] => {
            os::println!("usage: arp [-n|-a] [IP]");
            os::println!("       arp -s IP MAC");
            os::println!("       arp -d IP");
            os::println!(
                "Static entries are permanent until flush/reconfiguration/link down/reboot."
            );
            os::println!("Use ip neigh flush dev eth0 to clear all entries; changes require root.");
            Ok(())
        }
        [] | ["-n"] | ["-a"] => show_neighbors(true, None),
        ["-n" | "-a", address] | [address] => show_neighbors(true, Some(Ipv4::parse(address)?.0)),
        ["-s", address, hardware] => os::neighbor_change(
            os::NETWORK_REPLACE,
            &ArpEntry {
                address: Ipv4::parse(address)?.0,
                mac: mac(hardware)?,
                reserved: [0; 6],
            },
        ),
        ["-d", address] => os::neighbor_change(
            os::NETWORK_DELETE,
            &ArpEntry {
                address: Ipv4::parse(address)?.0,
                ..ArpEntry::default()
            },
        ),
        _ => Err(INVALID),
    }
}
