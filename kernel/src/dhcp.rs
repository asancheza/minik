//! Explicit opt-in DHCP. All state is protected by the existing SMP kernel gate.
use crate::{clock, dhcp_packet, jobs, net, rtl8139, socket};
use minik_abi::*;

static mut CONFIG: NetworkConfig = NetworkConfig {
    mode: NETWORK_STATIC,
    timeout_ms: 0,
    address: [10, 0, 2, 15],
    netmask: [255, 255, 255, 0],
    gateway: [10, 0, 2, 2],
    dns: [10, 0, 2, 3],
};
static mut LEASE: NetworkLease = NetworkLease {
    state: LEASE_STATIC,
    expires_ms: 0,
    renew_ms: 0,
    rebind_ms: 0,
    server: [0; 4],
    reserved: [0; 4],
    error: 0,
};
static mut BUSY_CONFIG: bool = false;
static mut PINGS: usize = 0;
static mut NEXT_XID: u32 = 0x4d4b0000;
static mut XID: u32 = 0;
static mut EXPECTED: u8 = 0;
static mut SERVER: [u8; 4] = [0; 4];
static mut REPLY: Option<dhcp_packet::Reply> = None;
static mut REPLY_MAC: [u8; 6] = [0; 6];
static mut LEASE_MAC: [u8; 6] = [0; 6];

pub fn config() -> NetworkConfig {
    unsafe { CONFIG }
}

pub fn lease() -> NetworkLease {
    tick();
    unsafe { LEASE }
}

pub fn ready() -> Result<(), i64> {
    tick();
    unsafe {
        if BUSY_CONFIG {
            Err(BUSY)
        } else if LEASE.state == LEASE_EXPIRED || CONFIG.address == [0; 4] || !net::link_up() {
            Err(NETWORK_DOWN)
        } else {
            Ok(())
        }
    }
}

pub struct PingGuard;

pub fn ping_guard() -> Result<PingGuard, i64> {
    ready()?;
    unsafe { PINGS += 1 };
    Ok(PingGuard)
}

impl Drop for PingGuard {
    fn drop(&mut self) {
        unsafe { PINGS -= 1 };
    }
}

struct ConfigGuard;
impl Drop for ConfigGuard {
    fn drop(&mut self) {
        unsafe {
            BUSY_CONFIG = false;
            EXPECTED = 0;
            REPLY = None;
        }
    }
}

pub fn configuration_idle() -> Result<(), i64> {
    rtl8139::mac()?;
    tick();
    unsafe {
        if BUSY_CONFIG || PINGS != 0 || socket::active() {
            return Err(BUSY);
        }
    }
    Ok(())
}

pub fn clear_address() -> Result<(), i64> {
    configuration_idle()?;
    unsafe {
        CONFIG.address = [0; 4];
        CONFIG.gateway = [0; 4];
        CONFIG.mode = NETWORK_STATIC;
        LEASE = NetworkLease::default();
    }
    net::clear_neighbors();
    net::clear_routes();
    Ok(())
}

pub fn set_gateway(gateway: [u8; 4]) {
    unsafe { CONFIG.gateway = gateway };
}

fn expire(error: i64) {
    unsafe {
        CONFIG.address = [0; 4];
        LEASE.state = LEASE_EXPIRED;
        LEASE.error = error;
    }
    net::clear_neighbors();
    net::clear_routes();
    socket::network_down();
}

pub fn tick() {
    unsafe {
        if LEASE.state == LEASE_BOUND && clock::millis() >= LEASE.expires_ms {
            expire(TIMED_OUT);
        }
    }
}

pub fn receive(
    source: [u8; 4],
    destination: [u8; 4],
    hardware: [u8; 6],
    packet: &[u8],
) -> Result<(), i64> {
    if packet.len() < 8
        || hardware == [0; 6]
        || hardware[0] & 1 != 0
        || net::word(packet, 0) != 67
        || net::word(packet, 2) != 68
        || net::word(packet, 4) as usize != packet.len()
        || net::word(packet, 6) != 0
            && net::transport_checksum(source, destination, 17, packet) != 0
    {
        return Err(INVALID);
    }
    unsafe {
        if !BUSY_CONFIG || EXPECTED == 0 {
            return Ok(());
        }
        let reply = dhcp_packet::decode(&packet[8..], XID, rtl8139::mac()?).map_err(|_| INVALID)?;
        if reply.kind != EXPECTED && !(EXPECTED == 5 && reply.kind == 6)
            || SERVER != [0; 4] && reply.server != SERVER
            || reply.server != source
            || destination != [255; 4]
                && destination != config().address
                && destination != reply.address
        {
            return Err(INVALID);
        }
        if REPLY.is_none() {
            REPLY = Some(reply);
            REPLY_MAC = hardware;
        }
    }
    Ok(())
}

fn send(kind: u8, offered: Option<dhcp_packet::Reply>, renew: bool) -> Result<(), i64> {
    let mut packet = [0; 328];
    packet[..3].copy_from_slice(&[1, 1, 6]);
    unsafe { packet[4..8].copy_from_slice(&XID.to_be_bytes()) };
    let rebind = renew && clock::millis() >= unsafe { LEASE.rebind_ms };
    if !renew || rebind {
        packet[10..12].copy_from_slice(&0x8000u16.to_be_bytes());
    }
    if renew {
        packet[12..16].copy_from_slice(&config().address);
    }
    packet[28..34].copy_from_slice(&rtl8139::mac()?);
    packet[236..240].copy_from_slice(&[99, 130, 83, 99]);
    packet[240..243].copy_from_slice(&[53, 1, kind]);
    packet[243..250].copy_from_slice(&[55, 5, 1, 3, 6, 51, 54]);
    let mut end = 250;
    if let Some(offer) = offered {
        packet[end..end + 2].copy_from_slice(&[50, 4]);
        packet[end + 2..end + 6].copy_from_slice(&offer.address);
        packet[end + 6..end + 8].copy_from_slice(&[54, 4]);
        packet[end + 8..end + 12].copy_from_slice(&offer.server);
        end += 12;
    }
    packet[end] = 255;
    let mut udp = [0; 336];
    net::put_word(&mut udp, 0, 68);
    net::put_word(&mut udp, 2, 67);
    // BOOTP minimum payload length is 300 bytes.
    let length = 308;
    net::put_word(&mut udp, 4, length);
    udp[8..308].copy_from_slice(&packet[..300]);
    net::send_ipv4_source(
        if renew { config().address } else { [0; 4] },
        if renew && !rebind {
            unsafe { LEASE.server }
        } else {
            [255; 4]
        },
        if renew && !rebind {
            unsafe { LEASE_MAC }
        } else {
            [255; 6]
        },
        17,
        &udp[..length as usize],
    )
}

async fn exchange(
    kind: u8,
    offered: Option<dhcp_packet::Reply>,
    renew: bool,
    deadline: u64,
) -> Result<dhcp_packet::Reply, i64> {
    unsafe {
        EXPECTED = if kind == 1 { 2 } else { 5 };
        SERVER = if kind == 1 {
            [0; 4]
        } else {
            offered.map_or(LEASE.server, |r| r.server)
        };
        REPLY = None;
    }
    let mut retry = 0;
    loop {
        if crate::process::cancelling() {
            return Err(CONNECTION_RESET);
        }
        let now = clock::millis();
        if renew {
            unsafe {
                if LEASE.state != LEASE_BOUND {
                    return Err(NETWORK_DOWN);
                }
                if now >= LEASE.rebind_ms {
                    SERVER = [0; 4];
                }
            }
        }
        if now >= deadline {
            return Err(TIMED_OUT);
        }
        if now >= retry {
            match send(kind, offered, renew) {
                Ok(()) => retry = now + 500,
                Err(WOULD_BLOCK) => {}
                Err(error) => return Err(error),
            }
        }
        net::poll();
        unsafe {
            if let Some(reply) = REPLY.take() {
                if reply.kind == 6 {
                    return Err(DHCP_NAK);
                }
                if let Some(offer) = offered {
                    if reply.address != offer.address {
                        return Err(INVALID);
                    }
                }
                return Ok(reply);
            }
        }
        jobs::device_wait(crate::irq::NETWORK, 10).await;
    }
}

pub async fn configure(request: NetworkConfig) -> Result<(), i64> {
    rtl8139::mac()?;
    tick();
    if request.mode > NETWORK_RENEW
        || request.mode != NETWORK_STATIC && !(1..=5000).contains(&request.timeout_ms)
        || request.mode == NETWORK_STATIC
            && (request.timeout_ms != 0
                || !dhcp_packet::valid_static(
                    request.address,
                    request.netmask,
                    request.gateway,
                    request.dns,
                ))
        || request.mode != NETWORK_STATIC
            && (request.address != [0; 4]
                || request.netmask != [0; 4]
                || request.gateway != [0; 4]
                || request.dns != [0; 4])
    {
        return Err(INVALID);
    }
    configuration_idle()?;
    if request.mode != NETWORK_STATIC && !net::link_up() {
        return Err(NETWORK_DOWN);
    }
    unsafe {
        if request.mode == NETWORK_RENEW && LEASE.state != LEASE_BOUND {
            return Err(NETWORK_DOWN);
        }
        BUSY_CONFIG = true;
    }
    let _guard = ConfigGuard;
    if request.mode == NETWORK_STATIC {
        unsafe {
            CONFIG = request;
            LEASE = NetworkLease::default();
        }
        net::clear_neighbors();
        net::clear_routes();
        return Ok(());
    }
    unsafe {
        NEXT_XID = NEXT_XID.wrapping_add(1);
        XID = NEXT_XID;
    }
    let deadline = clock::millis() + request.timeout_ms;
    let result = async {
        if request.mode == NETWORK_RENEW {
            exchange(3, None, true, deadline).await
        } else {
            let offer = exchange(1, None, false, deadline).await?;
            exchange(3, Some(offer), false, deadline).await
        }
    }
    .await;
    if crate::process::cancelling() {
        return Err(CONNECTION_RESET);
    }
    match result {
        Ok(reply) => {
            let now = clock::millis();
            unsafe {
                CONFIG = NetworkConfig {
                    mode: NETWORK_DHCP,
                    timeout_ms: 0,
                    address: reply.address,
                    netmask: reply.mask,
                    gateway: reply.router,
                    dns: reply.dns,
                };
                LEASE = NetworkLease {
                    state: LEASE_BOUND,
                    expires_ms: now + u64::from(reply.seconds) * 1000,
                    renew_ms: now + u64::from(reply.renew) * 1000,
                    rebind_ms: now + u64::from(reply.rebind) * 1000,
                    server: reply.server,
                    reserved: [0; 4],
                    error: 0,
                };
                LEASE_MAC = REPLY_MAC;
            }
            net::clear_neighbors();
            net::clear_routes();
            Ok(())
        }
        Err(error) => {
            unsafe { LEASE.error = error };
            if request.mode == NETWORK_RENEW && error == DHCP_NAK {
                expire(error);
            }
            Err(error)
        }
    }
}
