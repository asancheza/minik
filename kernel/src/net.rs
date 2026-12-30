use crate::{clock, dhcp, rtl8139, socket};
use minik_abi::{
    ArpEntry, NetworkInfo, PingReply, RouteEntry, TraceReply, ARP_PERMANENT, EXISTS,
    HOST_UNREACHABLE, INVALID, NETWORK_ADD, NETWORK_DELETE, NETWORK_FLUSH, NETWORK_FULL, NOT_FOUND,
    ROUTE_CONNECTED, TIMED_OUT, TTL_EXPIRED,
};

pub(crate) fn local_address() -> [u8; 4] {
    dhcp::config().address
}

pub(crate) fn clear_neighbors() {
    unsafe { NEIGHBORS = [Neighbor::EMPTY; 8] };
}

static mut LINK_UP: bool = true;
static mut ROUTES: [Option<RouteEntry>; 8] = [None; 8];
static mut DEFAULT_METRIC: u64 = 0;

pub fn link_up() -> bool {
    unsafe { LINK_UP }
}

pub fn set_link(up: bool) -> Result<(), i64> {
    dhcp::configuration_idle()?;
    unsafe { LINK_UP = up };
    if !up {
        clear_neighbors();
    }
    Ok(())
}

pub(crate) fn clear_routes() {
    unsafe {
        ROUTES = [None; 8];
        DEFAULT_METRIC = 0;
    }
}

fn mask(prefix: u64) -> u32 {
    if prefix == 0 {
        0
    } else {
        u32::MAX << (32 - prefix)
    }
}

pub fn route_entry(index: usize) -> Result<Option<RouteEntry>, i64> {
    Ok(route_entries()?.into_iter().flatten().nth(index))
}

fn route_entries() -> Result<[Option<RouteEntry>; 10], i64> {
    rtl8139::mac()?;
    dhcp::tick();
    let config = dhcp::config();
    let mut entries = [None; 10];
    if config.address != [0; 4] {
        entries[0] = Some(RouteEntry {
            destination: (u32::from_be_bytes(config.address) & u32::from_be_bytes(config.netmask))
                .to_be_bytes(),
            prefix: u64::from(u32::from_be_bytes(config.netmask).count_ones()),
            flags: ROUTE_CONNECTED,
            ..RouteEntry::default()
        });
        if config.gateway != [0; 4] {
            entries[1] = Some(RouteEntry {
                gateway: config.gateway,
                metric: unsafe { DEFAULT_METRIC },
                ..RouteEntry::default()
            });
        }
    }
    unsafe { entries[2..].copy_from_slice(&ROUTES) };
    Ok(entries)
}

pub fn route_lookup(destination: [u8; 4]) -> Result<RouteEntry, i64> {
    dhcp::ready()?;
    if !unicast(destination) {
        return Err(INVALID);
    }
    if destination == local_address() {
        return Ok(RouteEntry {
            destination,
            prefix: 32,
            flags: ROUTE_CONNECTED,
            ..RouteEntry::default()
        });
    }
    let mut best: Option<RouteEntry> = None;
    for entry in route_entries()?.into_iter().flatten() {
        if u32::from_be_bytes(destination) & mask(entry.prefix)
            != u32::from_be_bytes(entry.destination)
        {
            continue;
        }
        if best.is_none_or(|old| {
            entry.prefix > old.prefix || entry.prefix == old.prefix && entry.metric < old.metric
        }) {
            best = Some(entry);
        }
    }
    best.ok_or(HOST_UNREACHABLE)
}

fn on_link(address: [u8; 4]) -> bool {
    let config = dhcp::config();
    config.address != [0; 4]
        && address != config.address
        && unicast(address)
        && u32::from_be_bytes(address) & u32::from_be_bytes(config.netmask)
            == u32::from_be_bytes(config.address) & u32::from_be_bytes(config.netmask)
}

pub fn route_change(operation: u64, entry: RouteEntry) -> Result<(), i64> {
    dhcp::configuration_idle()?;
    if operation == NETWORK_FLUSH {
        clear_routes();
        dhcp::set_gateway([0; 4]);
        return Ok(());
    }
    if operation > NETWORK_DELETE
        || entry.prefix > 32
        || entry.flags != 0
        || entry.metric > u64::from(u32::MAX)
        || u32::from_be_bytes(entry.destination) & !mask(entry.prefix) != 0
        || entry.prefix != 0 && (entry.destination[0] >= 224 || entry.destination[0] == 127)
        || entry.gateway != [0; 4] && !on_link(entry.gateway)
        || dhcp::config().address == [0; 4]
    {
        return Err(INVALID);
    }
    if entry.prefix == 0 {
        let gateway = dhcp::config().gateway;
        if operation == NETWORK_DELETE {
            if gateway == [0; 4] || entry.gateway != [0; 4] && entry.gateway != gateway {
                return Err(NOT_FOUND);
            }
            dhcp::set_gateway([0; 4]);
        } else {
            if entry.gateway == [0; 4] {
                return Err(INVALID);
            }
            if operation == NETWORK_ADD && gateway != [0; 4] {
                return Err(EXISTS);
            }
            dhcp::set_gateway(entry.gateway);
            unsafe { DEFAULT_METRIC = entry.metric };
        }
        return Ok(());
    }
    if let Some(connected) = route_entry(0)? {
        if entry.destination == connected.destination && entry.prefix == connected.prefix {
            return Err(INVALID);
        }
    }
    unsafe {
        let index = ROUTES.iter().position(|old| {
            old.is_some_and(|old| {
                old.destination == entry.destination && old.prefix == entry.prefix
            })
        });
        if operation == NETWORK_DELETE {
            let index = index.ok_or(NOT_FOUND)?;
            if entry.gateway != [0; 4] && ROUTES[index].unwrap().gateway != entry.gateway {
                return Err(NOT_FOUND);
            }
            ROUTES[index] = None;
        } else {
            if operation == NETWORK_ADD && index.is_some() {
                return Err(EXISTS);
            }
            let index = index
                .or_else(|| ROUTES.iter().position(Option::is_none))
                .ok_or(NETWORK_FULL)?;
            ROUTES[index] = Some(entry);
        }
    }
    Ok(())
}
const ARP_LIFETIME: u64 = 60_000;
const PAYLOAD_SIZE: usize = 32;

#[derive(Clone, Copy)]
struct Neighbor {
    used: bool,
    entry: ArpEntry,
    updated: u64,
}

impl Neighbor {
    const EMPTY: Self = Self {
        used: false,
        entry: ArpEntry {
            address: [0; 4],
            mac: [0; 6],
            reserved: [0; 6],
        },
        updated: 0,
    };
}

struct Pending {
    active: bool,
    target: [u8; 4],
    identifier: u16,
    sequence: u16,
    payload: [u8; PAYLOAD_SIZE],
    started: u64,
    reply: Option<TraceReply>,
}

static mut NEIGHBORS: [Neighbor; 8] = [Neighbor::EMPTY; 8];
static mut NEXT_IP_ID: u16 = 1;
static mut DROPPED: u64 = 0;
static mut PENDING: Pending = Pending {
    active: false,
    target: [0; 4],
    identifier: 0,
    sequence: 0,
    payload: [0; PAYLOAD_SIZE],
    started: 0,
    reply: None,
};
static mut PING_LOCK: crate::jobs::Mutex = crate::jobs::Mutex::NEW;

pub(crate) fn word(data: &[u8], offset: usize) -> u16 {
    u16::from_be_bytes([data[offset], data[offset + 1]])
}

pub(crate) fn put_word(data: &mut [u8], offset: usize, value: u16) {
    data[offset..offset + 2].copy_from_slice(&value.to_be_bytes());
}

fn address(data: &[u8]) -> [u8; 4] {
    [data[0], data[1], data[2], data[3]]
}

fn mac(data: &[u8]) -> [u8; 6] {
    [data[0], data[1], data[2], data[3], data[4], data[5]]
}

pub(crate) fn unicast(ip: [u8; 4]) -> bool {
    ip[0] != 0 && ip[0] != 127 && ip[0] < 224 && ip != [255; 4] && {
        let config = dhcp::config();
        let mask = u32::from_be_bytes(config.netmask);
        let value = u32::from_be_bytes(ip);
        value & mask != u32::from_be_bytes(config.address) & mask
            || !mask <= 1
            || value & !mask != 0 && value & !mask != !mask
    }
}

fn checksum(data: &[u8]) -> u16 {
    let mut sum = 0u32;
    for pair in data.chunks(2) {
        sum += u32::from(pair[0]) << 8;
        if pair.len() == 2 {
            sum += u32::from(pair[1]);
        }
    }
    while sum >> 16 != 0 {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    !(sum as u16)
}

pub(crate) fn transport_checksum(
    source: [u8; 4],
    destination: [u8; 4],
    protocol: u8,
    data: &[u8],
) -> u16 {
    let mut packet = [0; 1512];
    packet[..4].copy_from_slice(&source);
    packet[4..8].copy_from_slice(&destination);
    packet[9] = protocol;
    put_word(&mut packet, 10, data.len() as u16);
    packet[12..12 + data.len()].copy_from_slice(data);
    checksum(&packet[..12 + data.len()])
}

pub fn init() -> Result<(), i64> {
    rtl8139::init()
}

pub fn info() -> Result<NetworkInfo, i64> {
    dhcp::tick();
    let config = dhcp::config();
    let (received, transmitted) = rtl8139::stats()?;
    Ok(NetworkInfo {
        mac: rtl8139::mac()?,
        reserved: [0; 2],
        address: config.address,
        gateway: config.gateway,
        netmask: config.netmask,
        dns: config.dns,
        received,
        transmitted,
        dropped: unsafe { DROPPED },
    })
}

fn neighbor(ip: [u8; 4]) -> Option<[u8; 6]> {
    unsafe {
        NEIGHBORS
            .iter()
            .find(|entry| {
                entry.used
                    && entry.entry.address == ip
                    && (entry.entry.reserved[0] == ARP_PERMANENT
                        || clock::millis() - entry.updated < ARP_LIFETIME)
            })
            .map(|entry| entry.entry.mac)
    }
}

pub fn arp_entry(index: usize) -> Result<Option<ArpEntry>, i64> {
    rtl8139::mac()?;
    unsafe {
        Ok(NEIGHBORS
            .iter()
            .filter(|entry| {
                entry.used
                    && (entry.entry.reserved[0] == ARP_PERMANENT
                        || clock::millis() - entry.updated < ARP_LIFETIME)
            })
            .nth(index)
            .map(|entry| entry.entry))
    }
}

pub fn neighbor_change(operation: u64, mut entry: ArpEntry) -> Result<(), i64> {
    dhcp::configuration_idle()?;
    if operation == NETWORK_FLUSH {
        clear_neighbors();
        return Ok(());
    }
    if operation > NETWORK_DELETE
        || !on_link(entry.address)
        || entry.reserved != [0; 6]
        || operation != NETWORK_DELETE && (entry.mac == [0; 6] || entry.mac[0] & 1 != 0)
    {
        return Err(INVALID);
    }
    unsafe {
        let now = clock::millis();
        let index = NEIGHBORS.iter().position(|old| {
            old.used
                && old.entry.address == entry.address
                && (old.entry.reserved[0] == ARP_PERMANENT || now - old.updated < ARP_LIFETIME)
        });
        if operation == NETWORK_DELETE {
            NEIGHBORS[index.ok_or(NOT_FOUND)?] = Neighbor::EMPTY;
        } else {
            if operation == NETWORK_ADD && index.is_some() {
                return Err(EXISTS);
            }
            let index = index
                .or_else(|| {
                    NEIGHBORS.iter().position(|old| {
                        !old.used
                            || old.entry.reserved[0] != ARP_PERMANENT
                                && now - old.updated >= ARP_LIFETIME
                    })
                })
                .ok_or(NETWORK_FULL)?;
            entry.reserved[0] = ARP_PERMANENT;
            NEIGHBORS[index] = Neighbor {
                used: true,
                entry,
                updated: now,
            };
        }
    }
    Ok(())
}

fn remember(ip: [u8; 4], hardware: [u8; 6]) {
    if !unicast(ip) || ip == local_address() || hardware[0] & 1 != 0 || hardware == [0; 6] {
        return;
    }
    unsafe {
        if NEIGHBORS.iter().any(|entry| {
            entry.used && entry.entry.address == ip && entry.entry.reserved[0] == ARP_PERMANENT
        }) {
            return;
        }
        let index = NEIGHBORS
            .iter()
            .position(|entry| entry.used && entry.entry.address == ip)
            .or_else(|| NEIGHBORS.iter().position(|entry| !entry.used))
            .or_else(|| {
                NEIGHBORS
                    .iter()
                    .enumerate()
                    .filter(|(_, entry)| entry.entry.reserved[0] != ARP_PERMANENT)
                    .min_by_key(|(_, entry)| entry.updated)
                    .map(|(index, _)| index)
            });
        let Some(index) = index else { return };
        NEIGHBORS[index] = Neighbor {
            used: true,
            entry: ArpEntry {
                address: ip,
                mac: hardware,
                reserved: [0; 6],
            },
            updated: clock::millis(),
        };
    }
}

fn ethernet(destination: [u8; 6], kind: u16, payload: &[u8]) -> Result<(), i64> {
    if !link_up() {
        return Err(minik_abi::NETWORK_DOWN);
    }
    if payload.len() > 1500 {
        return Err(INVALID);
    }
    let mut frame = [0; 1514];
    frame[..6].copy_from_slice(&destination);
    frame[6..12].copy_from_slice(&rtl8139::mac()?);
    put_word(&mut frame, 12, kind);
    frame[14..14 + payload.len()].copy_from_slice(payload);
    rtl8139::send(&frame[..14 + payload.len()])
}

fn send_arp(operation: u16, target: [u8; 4], hardware: [u8; 6]) -> Result<(), i64> {
    let mut packet = [0; 28];
    put_word(&mut packet, 0, 1);
    put_word(&mut packet, 2, 0x0800);
    packet[4] = 6;
    packet[5] = 4;
    put_word(&mut packet, 6, operation);
    packet[8..14].copy_from_slice(&rtl8139::mac()?);
    packet[14..18].copy_from_slice(&local_address());
    packet[18..24].copy_from_slice(&hardware);
    packet[24..28].copy_from_slice(&target);
    ethernet(
        if operation == 1 { [255; 6] } else { hardware },
        0x0806,
        &packet,
    )
}

fn receive_arp(packet: &[u8], source_mac: [u8; 6]) -> Result<(), i64> {
    if packet.len() < 28
        || word(packet, 0) != 1
        || word(packet, 2) != 0x0800
        || packet[4..6] != [6, 4]
        || local_address() == [0; 4]
        || address(&packet[24..28]) != local_address()
        || mac(&packet[8..14]) != source_mac
    {
        return Err(INVALID);
    }
    let operation = word(packet, 6);
    if operation != 1 && operation != 2 {
        return Err(INVALID);
    }
    let sender = address(&packet[14..18]);
    remember(sender, source_mac);
    if operation == 1 {
        send_arp(2, sender, source_mac)?;
    }
    Ok(())
}

pub(crate) fn send_ipv4(
    destination: [u8; 4],
    hardware: [u8; 6],
    protocol: u8,
    body: &[u8],
) -> Result<(), i64> {
    dhcp::ready()?;
    send_ipv4_source(local_address(), destination, hardware, protocol, body)
}

pub(crate) fn send_ipv4_source(
    source: [u8; 4],
    destination: [u8; 4],
    hardware: [u8; 6],
    protocol: u8,
    body: &[u8],
) -> Result<(), i64> {
    send_ipv4_source_ttl(source, destination, hardware, protocol, body, 64)
}

fn send_ipv4_source_ttl(
    source: [u8; 4],
    destination: [u8; 4],
    hardware: [u8; 6],
    protocol: u8,
    body: &[u8],
    ttl: u8,
) -> Result<(), i64> {
    if body.len() > 1480 {
        return Err(INVALID);
    }
    let mut packet = [0; 1500];
    let length = 20 + body.len();
    packet[0] = 0x45;
    put_word(&mut packet, 2, length as u16);
    unsafe {
        put_word(&mut packet, 4, NEXT_IP_ID);
        NEXT_IP_ID = NEXT_IP_ID.wrapping_add(1);
    }
    put_word(&mut packet, 6, 0x4000);
    packet[8] = ttl;
    packet[9] = protocol;
    packet[12..16].copy_from_slice(&source);
    packet[16..20].copy_from_slice(&destination);
    let sum = checksum(&packet[..20]);
    put_word(&mut packet, 10, sum);
    packet[20..length].copy_from_slice(body);
    if destination == local_address() && destination != [0; 4] {
        receive_ipv4(&packet[..length], rtl8139::mac()?)
    } else {
        ethernet(hardware, 0x0800, &packet[..length])
    }
}

pub(crate) async fn send_ipv4_wait(
    destination: [u8; 4],
    hardware: [u8; 6],
    protocol: u8,
    body: &[u8],
) -> Result<(), i64> {
    send_ipv4_wait_ttl(destination, hardware, protocol, body, 64).await
}

async fn send_ipv4_wait_ttl(
    destination: [u8; 4],
    hardware: [u8; 6],
    protocol: u8,
    body: &[u8],
    ttl: u8,
) -> Result<(), i64> {
    let start = clock::millis();
    loop {
        if crate::process::cancelling() {
            return Err(minik_abi::CONNECTION_RESET);
        }
        dhcp::ready()?;
        match send_ipv4_source_ttl(local_address(), destination, hardware, protocol, body, ttl) {
            Err(minik_abi::WOULD_BLOCK) => {
                if clock::millis() - start > 100 {
                    return Err(TIMED_OUT);
                }
                crate::jobs::device_wait(crate::irq::NETWORK, 10).await;
            }
            result => return result,
        }
    }
}

fn receive_ipv4(packet: &[u8], source_mac: [u8; 6]) -> Result<(), i64> {
    if packet.len() < 20 || packet[0] >> 4 != 4 {
        return Err(INVALID);
    }
    let header = usize::from(packet[0] & 15) * 4;
    let length = usize::from(word(packet, 2));
    if header < 20
        || header > packet.len()
        || length < header
        || length > packet.len()
        || checksum(&packet[..header]) != 0
        || word(packet, 6) & 0x3fff != 0
        || packet[8] == 0
    {
        return Err(INVALID);
    }
    let destination = address(&packet[16..20]);
    let source = address(&packet[12..16]);
    let body = &packet[header..length];
    if packet[9] == 17 && body.len() >= 4 && word(body, 2) == 68 {
        return dhcp::receive(source, destination, source_mac, body);
    }
    if destination != local_address() || local_address() == [0; 4] {
        return Ok(());
    }
    if !unicast(source) {
        return Err(INVALID);
    }
    if packet[9] == 6 || packet[9] == 17 {
        return socket::receive(source, source_mac, packet[9], &packet[header..length]);
    }
    if packet[9] != 1 {
        return Ok(());
    }
    let icmp = &packet[header..length];
    if !unicast(source) || icmp.len() < 8 || checksum(icmp) != 0 {
        return Err(INVALID);
    }
    match (icmp[0], icmp[1]) {
        (8, 0) => {
            let mut reply = [0; 1480];
            if icmp.len() > reply.len() {
                return Err(INVALID);
            }
            reply[..icmp.len()].copy_from_slice(icmp);
            reply[0] = 0;
            put_word(&mut reply, 2, 0);
            let sum = checksum(&reply[..icmp.len()]);
            put_word(&mut reply, 2, sum);
            send_ipv4(source, source_mac, 1, &reply[..icmp.len()])?;
        }
        (0, 0) => unsafe {
            if PENDING.active
                && source == PENDING.target
                && word(icmp, 4) == PENDING.identifier
                && word(icmp, 6) == PENDING.sequence
                && icmp[8..] == PENDING.payload
            {
                PENDING.reply = Some(TraceReply {
                    reply: PingReply {
                        address: source,
                        ttl: packet[8],
                        reserved: [0; 3],
                        sequence: u64::from(PENDING.sequence),
                        bytes: (icmp.len() - 8) as u64,
                        elapsed_ms: clock::millis() - PENDING.started,
                    },
                    kind: 0,
                    code: 0,
                });
            }
        },
        (3, _) | (11, _) => unsafe {
            let quoted = &icmp[8..];
            if quoted.len() >= 20 && quoted[0] >> 4 == 4 {
                let inner_header = usize::from(quoted[0] & 15) * 4;
                if inner_header >= 20
                    && quoted.len() >= inner_header + 8
                    && quoted[9] == 1
                    && quoted[inner_header] == 8
                    && quoted[inner_header + 1] == 0
                    && address(&quoted[12..16]) == local_address()
                    && address(&quoted[16..20]) == PENDING.target
                    && PENDING.active
                    && word(quoted, inner_header + 4) == PENDING.identifier
                    && word(quoted, inner_header + 6) == PENDING.sequence
                {
                    PENDING.reply = Some(TraceReply {
                        reply: PingReply {
                            address: source,
                            ttl: packet[8],
                            reserved: [0; 3],
                            sequence: u64::from(PENDING.sequence),
                            bytes: 0,
                            elapsed_ms: clock::millis() - PENDING.started,
                        },
                        kind: u64::from(icmp[0]),
                        code: u64::from(icmp[1]),
                    });
                }
            }
        },
        _ => {}
    }
    Ok(())
}

pub fn poll() {
    dhcp::tick();
    if !link_up() || rtl8139::mac().is_err() {
        return;
    }
    let mut frame = [0; rtl8139::FRAME_CAPACITY];
    for _ in 0..32 {
        let result = match rtl8139::receive(&mut frame) {
            Ok(Some(length)) if length >= 14 => match word(&frame, 12) {
                0x0806 => receive_arp(&frame[14..length], mac(&frame[6..12])),
                0x0800 => receive_ipv4(&frame[14..length], mac(&frame[6..12])),
                _ => Ok(()),
            },
            Ok(None) => break,
            Ok(Some(_)) => Err(INVALID),
            Err(error) => Err(error),
        };
        if result.is_err() {
            unsafe {
                DROPPED += 1;
            }
        }
    }
    socket::tick();
}

pub(crate) async fn resolve(destination: [u8; 4], timeout_ms: u64) -> Result<[u8; 6], i64> {
    dhcp::ready()?;
    if destination == local_address() {
        return rtl8139::mac();
    }
    let route = route_lookup(destination)?;
    let target = if route.gateway == [0; 4] {
        destination
    } else {
        route.gateway
    };
    if let Some(hardware) = neighbor(target) {
        return Ok(hardware);
    }
    let tx_start = clock::millis();
    loop {
        if crate::process::cancelling() {
            return Err(minik_abi::CONNECTION_RESET);
        }
        match send_arp(1, target, [0; 6]) {
            Err(minik_abi::WOULD_BLOCK) => {
                if clock::millis() - tx_start > 100 {
                    return Err(TIMED_OUT);
                }
                crate::jobs::device_wait(crate::irq::NETWORK, 10).await;
            }
            result => {
                result?;
                break;
            }
        }
    }
    let start = clock::millis();
    while clock::millis() - start < timeout_ms {
        if crate::process::cancelling() {
            return Err(minik_abi::CONNECTION_RESET);
        }
        dhcp::ready()?;
        poll();
        if let Some(hardware) = neighbor(target) {
            return Ok(hardware);
        }
        crate::jobs::device_wait(crate::irq::NETWORK, 10).await;
    }
    Err(TIMED_OUT)
}

pub async fn ping(
    destination: [u8; 4],
    sequence: u64,
    pid: u64,
    timeout_ms: u64,
) -> Result<PingReply, i64> {
    let response = trace(destination, sequence, pid, timeout_ms, 64).await?;
    match response.kind {
        0 => Ok(response.reply),
        3 => Err(HOST_UNREACHABLE),
        _ => Err(TTL_EXPIRED),
    }
}

pub async fn trace(
    destination: [u8; 4],
    sequence: u64,
    pid: u64,
    timeout_ms: u64,
    ttl: u8,
) -> Result<TraceReply, i64> {
    rtl8139::mac()?;
    let _network = dhcp::ping_guard()?;
    if !unicast(destination)
        || sequence > u16::MAX as u64
        || ttl == 0
        || !(1..=5000).contains(&timeout_ms)
    {
        return Err(INVALID);
    }
    let _lease = unsafe { crate::jobs::acquire(core::ptr::addr_of_mut!(PING_LOCK)).await };
    let hardware = resolve(destination, timeout_ms).await?;
    let identifier = 0x4d4b ^ pid as u16;
    let mut echo = [0; 8 + PAYLOAD_SIZE];
    echo[0] = 8;
    put_word(&mut echo, 4, identifier);
    put_word(&mut echo, 6, sequence as u16);
    for (index, byte) in echo[8..].iter_mut().enumerate() {
        *byte = (index as u8).wrapping_add(sequence as u8);
    }
    let sum = checksum(&echo);
    put_word(&mut echo, 2, sum);
    unsafe {
        PENDING = Pending {
            active: true,
            target: destination,
            identifier,
            sequence: sequence as u16,
            payload: echo[8..].try_into().expect("fixed echo payload"),
            started: clock::millis(),
            reply: None,
        };
    }
    let result = async {
        send_ipv4_wait_ttl(destination, hardware, 1, &echo, ttl).await?;
        loop {
            if crate::process::cancelling() {
                return Err(minik_abi::CONNECTION_RESET);
            }
            poll();
            dhcp::ready()?;
            unsafe {
                if let Some(reply) = PENDING.reply {
                    return Ok(reply);
                }
                if clock::millis() - PENDING.started >= timeout_ms {
                    return Err(TIMED_OUT);
                }
            }
            crate::jobs::device_wait(crate::irq::NETWORK, 10).await;
        }
    }
    .await;
    unsafe {
        PENDING.active = false;
    }
    result
}
