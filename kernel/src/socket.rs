use crate::{clock, log, net, rtl8139};
use minik_abi::*;
use net::{put_word, word};

const CAPACITY: usize = 16;
const MSS: usize = 536;
const FIN: u8 = 1;
const SYN: u8 = 2;
const RST: u8 = 4;
const PSH: u8 = 8;
const ACK: u8 = 16;

#[derive(Clone, Copy)]
struct Datagram {
    peer: SocketAddress,
    length: usize,
    data: [u8; MAX_DATAGRAM],
}

impl Datagram {
    const EMPTY: Self = Self {
        peer: SocketAddress::new([0; 4], 0),
        length: 0,
        data: [0; MAX_DATAGRAM],
    };
}

struct Socket {
    owner: u64,
    handle: u64,
    kind: u64,
    port: u16,
    address: [u8; 4],
    peer: SocketAddress,
    hardware: [u8; 6],
    datagrams: [Datagram; 4],
    head: usize,
    queued: usize,
    data: [u8; SOCKET_BUFFER],
    length: usize,
    connected: bool,
    connecting: bool,
    backlog: usize,
    listener: u64,
    pending_deadline: u64,
    closing: bool,
    write_closed: bool,
    eof: bool,
    error: Option<i64>,
    send_next: u32,
    send_unacked: u32,
    receive_next: u32,
    peer_window: u16,
    peer_mss: usize,
    tx_active: bool,
    tx_sequence: u32,
    tx_flags: u8,
    tx_data: [u8; MSS],
    tx_length: usize,
    retry_at: u64,
    deadline: u64,
}

impl Socket {
    const EMPTY: Self = Self {
        owner: 0,
        handle: 0,
        kind: 0,
        port: 0,
        address: [0; 4],
        peer: SocketAddress::new([0; 4], 0),
        hardware: [0; 6],
        datagrams: [Datagram::EMPTY; 4],
        head: 0,
        queued: 0,
        data: [0; SOCKET_BUFFER],
        length: 0,
        connected: false,
        connecting: false,
        backlog: 0,
        listener: 0,
        pending_deadline: 0,
        closing: false,
        write_closed: false,
        eof: false,
        error: None,
        send_next: 0,
        send_unacked: 0,
        receive_next: 0,
        peer_window: 0,
        peer_mss: MSS,
        tx_active: false,
        tx_sequence: 0,
        tx_flags: 0,
        tx_data: [0; MSS],
        tx_length: 0,
        retry_at: 0,
        deadline: 0,
    };
}

static mut SOCKETS: [Socket; CAPACITY] = [const { Socket::EMPTY }; CAPACITY];
static mut NEXT_HANDLE: u64 = 1;
static mut NEXT_PORT: u16 = 49152;

pub fn active() -> bool {
    unsafe { SOCKETS.iter().any(|s| s.owner != 0) }
}

pub fn network_down() {
    for s in unsafe { SOCKETS.iter_mut() }.filter(|s| s.owner != 0) {
        s.error = Some(NETWORK_DOWN);
        s.tx_active = false;
        s.connected = false;
        s.connecting = false;
        s.length = 0;
        s.queued = 0;
    }
}

pub fn diagnostic(owner: u64, all: bool, index: usize) -> Option<SocketDiagnostic> {
    unsafe {
        SOCKETS
            .iter()
            .filter(|s| s.owner != 0 && (all || s.owner == owner))
            .nth(index)
            .map(|s| SocketDiagnostic {
                owner: s.owner,
                handle: s.handle,
                kind: s.kind,
                local: SocketAddress::new(s.address, s.port),
                peer: s.peer,
                state: if s.error.is_some() {
                    5
                } else if s.closing || s.write_closed {
                    4
                } else if s.backlog != 0 {
                    3
                } else if s.connecting {
                    1
                } else if s.connected {
                    2
                } else {
                    0
                },
                received_bytes: if s.kind == UDP {
                    (0..s.queued)
                        .map(|offset| {
                            s.datagrams[(s.head + offset) % s.datagrams.len()].length as u64
                        })
                        .sum()
                } else {
                    s.length as u64
                },
                queued_datagrams: s.queued as u64,
                unacknowledged_bytes: s.send_next.wrapping_sub(s.send_unacked) as u64,
                error: s.error.unwrap_or(0),
            })
    }
}

fn index(owner: u64, handle: u64) -> Result<usize, i64> {
    unsafe {
        SOCKETS
            .iter()
            .position(|s| s.owner == owner && s.handle == handle && owner != 0 && s.listener == 0)
            .ok_or(BAD_SOCKET)
    }
}

fn timeout(value: u64) -> Result<(), i64> {
    if value > 5000 {
        Err(INVALID)
    } else {
        Ok(())
    }
}

fn valid_peer(peer: SocketAddress) -> Result<(), i64> {
    if peer.port == 0 || !net::unicast(peer.address) || peer.reserved != [0; 2] {
        Err(INVALID)
    } else {
        Ok(())
    }
}

fn available(kind: u64, port: u16, except: usize) -> bool {
    unsafe {
        !SOCKETS
            .iter()
            .enumerate()
            .any(|(i, s)| i != except && s.owner != 0 && s.kind == kind && s.port == port)
    }
}

fn ephemeral(kind: u64) -> Result<u16, i64> {
    for _ in 49152..=u16::MAX {
        let port = unsafe {
            let port = NEXT_PORT;
            NEXT_PORT = if port == u16::MAX { 49152 } else { port + 1 };
            port
        };
        if available(kind, port, CAPACITY) {
            return Ok(port);
        }
    }
    Err(ADDRESS_IN_USE)
}

pub fn create(owner: u64, kind: u64) -> Result<u64, i64> {
    rtl8139::mac()?;
    crate::dhcp::ready()?;
    if kind != UDP && kind != TCP {
        return Err(INVALID);
    }
    let i = unsafe { SOCKETS.iter().position(|s| s.owner == 0).ok_or(NO_MEMORY)? };
    let port = ephemeral(kind)?;
    unsafe {
        if NEXT_HANDLE > i64::MAX as u64 {
            return Err(NO_MEMORY);
        }
        SOCKETS[i] = Socket::EMPTY;
        SOCKETS[i].owner = owner;
        SOCKETS[i].handle = NEXT_HANDLE;
        SOCKETS[i].kind = kind;
        SOCKETS[i].port = port;
        SOCKETS[i].address = net::local_address();
        NEXT_HANDLE += 1;
        Ok(SOCKETS[i].handle)
    }
}

pub fn bind(owner: u64, handle: u64, local: SocketAddress) -> Result<(), i64> {
    let i = index(owner, handle)?;
    crate::dhcp::ready()?;
    if local.port == 0
        || local.reserved != [0; 2]
        || local.address != [0; 4] && local.address != net::local_address()
        || local.port == 68 && unsafe { SOCKETS[i].kind == UDP }
    {
        return Err(INVALID);
    }
    unsafe {
        let s = &SOCKETS[i];
        if s.connected || s.connecting || s.backlog != 0 || s.queued != 0 {
            return Err(INVALID);
        }
        if !available(s.kind, local.port, i) {
            return Err(ADDRESS_IN_USE);
        }
        SOCKETS[i].port = local.port;
    }
    Ok(())
}

pub fn listen(owner: u64, handle: u64, backlog: u64) -> Result<(), i64> {
    let i = index(owner, handle)?;
    crate::dhcp::ready()?;
    if backlog == 0 || backlog > MAX_BACKLOG as u64 {
        return Err(INVALID);
    }
    unsafe {
        let s = &mut SOCKETS[i];
        if s.kind != TCP || s.connected || s.connecting || s.backlog != 0 || s.error.is_some() {
            return Err(INVALID);
        }
        s.backlog = backlog as usize;
    }
    Ok(())
}

pub fn local(owner: u64, handle: u64) -> Result<SocketAddress, i64> {
    let i = index(owner, handle)?;
    Ok(SocketAddress::new(unsafe { SOCKETS[i].address }, unsafe {
        SOCKETS[i].port
    }))
}

pub fn accept(owner: u64, handle: u64) -> Result<(u64, SocketAddress), i64> {
    let i = index(owner, handle)?;
    unsafe {
        if let Some(error) = SOCKETS[i].error {
            return Err(error);
        }
        if SOCKETS[i].backlog == 0 {
            return Err(NOT_LISTENING);
        }
        let child = SOCKETS
            .iter_mut()
            .filter(|s| s.listener == handle && s.connected && s.error.is_none())
            .min_by_key(|s| s.handle)
            .ok_or(WOULD_BLOCK)?;
        child.listener = 0;
        child.pending_deadline = 0;
        Ok((child.handle, child.peer))
    }
}

struct Segment {
    peer: SocketAddress,
    hardware: [u8; 6],
    port: u16,
    sequence: u32,
    acknowledgement: u32,
    flags: u8,
    window: u16,
    data: [u8; MSS],
    length: usize,
}

fn segment(i: usize, pending: bool) -> Segment {
    unsafe {
        let s = &SOCKETS[i];
        Segment {
            peer: s.peer,
            hardware: s.hardware,
            port: s.port,
            sequence: if pending { s.tx_sequence } else { s.send_next },
            acknowledgement: s.receive_next,
            flags: if pending { s.tx_flags } else { ACK },
            window: (SOCKET_BUFFER - s.length) as u16,
            data: if pending { s.tx_data } else { [0; MSS] },
            length: if pending { s.tx_length } else { 0 },
        }
    }
}

fn transmit(s: &Segment) -> Result<(), i64> {
    let header = if s.flags & SYN != 0 { 24 } else { 20 };
    let mut packet = [0; 24 + MSS];
    put_word(&mut packet, 0, s.port);
    put_word(&mut packet, 2, s.peer.port);
    packet[4..8].copy_from_slice(&s.sequence.to_be_bytes());
    packet[8..12].copy_from_slice(&s.acknowledgement.to_be_bytes());
    packet[12] = (header as u8 / 4) << 4;
    packet[13] = s.flags;
    put_word(&mut packet, 14, s.window);
    if header == 24 {
        packet[20..24].copy_from_slice(&[2, 4, 2, 24]);
    }
    packet[header..header + s.length].copy_from_slice(&s.data[..s.length]);
    let length = header + s.length;
    let sum = net::transport_checksum(net::local_address(), s.peer.address, 6, &packet[..length]);
    put_word(&mut packet, 16, sum);
    net::send_ipv4(s.peer.address, s.hardware, 6, &packet[..length])
}

fn emit(i: usize, pending: bool) -> Result<(), i64> {
    let packet = segment(i, pending);
    let result = transmit(&packet);
    unsafe {
        if let Err(error) = result {
            if error != WOULD_BLOCK {
                SOCKETS[i].error = Some(error);
            }
        }
        if pending {
            SOCKETS[i].retry_at =
                clock::millis() + if result == Err(WOULD_BLOCK) { 1 } else { 400 };
        }
    }
    result
}

async fn emit_wait(i: usize, pending: bool) -> Result<(), i64> {
    let start = clock::millis();
    loop {
        if crate::process::cancelling() {
            return Err(CONNECTION_RESET);
        }
        match emit(i, pending) {
            Err(WOULD_BLOCK) => {
                if clock::millis() - start > 100 {
                    unsafe { SOCKETS[i].error = Some(TIMED_OUT) };
                    return Err(TIMED_OUT);
                }
                crate::jobs::device_wait(crate::irq::NETWORK, 10).await;
            }
            result => return result,
        }
    }
}

fn queue(i: usize, flags: u8, bytes: &[u8], deadline: u64) -> Result<(), i64> {
    unsafe {
        let s = &mut SOCKETS[i];
        s.tx_sequence = s.send_next;
        s.tx_flags = flags;
        s.tx_length = bytes.len();
        s.tx_data[..bytes.len()].copy_from_slice(bytes);
        s.send_next = s
            .send_next
            .wrapping_add(bytes.len() as u32 + u32::from(flags & (SYN | FIN) != 0));
        s.tx_active = true;
        s.deadline = deadline;
    }
    emit(i, true)
}

async fn queue_wait(i: usize, flags: u8, bytes: &[u8], deadline: u64) -> Result<(), i64> {
    match queue(i, flags, bytes, deadline) {
        Err(WOULD_BLOCK) => emit_wait(i, true).await,
        result => result,
    }
}

pub fn tick() {
    let now = clock::millis();
    let mut retries = [false; CAPACITY];
    for (s, retry) in unsafe { SOCKETS.iter_mut() }.zip(&mut retries) {
        if s.owner != 0 && s.tx_active && s.error.is_none() {
            if now >= s.deadline {
                s.error = Some(TIMED_OUT);
                s.tx_active = false;
            } else {
                *retry = now >= s.retry_at;
            }
        }
    }
    // Keep references to the socket table out of loopback receive callbacks.
    for (i, retry) in retries.into_iter().enumerate() {
        if retry {
            // emit records a driver failure on the socket for the waiting syscall.
            if emit(i, true).is_err() {
                continue;
            }
        }
    }
    let expired = unsafe {
        SOCKETS
            .each_ref()
            .map(|s| s.listener != 0 && (s.error.is_some() || now >= s.pending_deadline))
    };
    for (i, expired) in expired.into_iter().enumerate() {
        if expired {
            abort(i);
        }
    }
}

async fn wait_ack(i: usize) -> Result<(), i64> {
    loop {
        if crate::process::cancelling() {
            return Err(CONNECTION_RESET);
        }
        net::poll();
        unsafe {
            let s = &SOCKETS[i];
            if let Some(error) = s.error {
                return Err(error);
            }
            if !s.tx_active {
                return Ok(());
            }
        }
        crate::jobs::device_wait(crate::irq::NETWORK, 10).await;
    }
}

pub async fn connect(
    owner: u64,
    handle: u64,
    peer: SocketAddress,
    timeout_ms: u64,
) -> Result<(), i64> {
    let i = index(owner, handle)?;
    valid_peer(peer)?;
    timeout(timeout_ms)?;
    if timeout_ms == 0 {
        return Err(INVALID);
    }
    unsafe {
        if SOCKETS[i].connected
            || SOCKETS[i].connecting
            || SOCKETS[i].backlog != 0
            || SOCKETS[i].error.is_some()
        {
            return Err(INVALID);
        }
    }
    let hardware = net::resolve(peer.address, timeout_ms).await?;
    unsafe {
        let s = &mut SOCKETS[i];
        s.peer = peer;
        s.hardware = hardware;
        if s.kind == UDP {
            s.connected = true;
            return Ok(());
        }
        s.connecting = true;
        // This is a functional sequence seed, not a production TCP ISN generator.
        s.send_next = (clock::millis() as u32)
            .wrapping_mul(65537)
            .wrapping_add(s.handle as u32);
        s.send_unacked = s.send_next;
    }
    queue_wait(i, SYN, &[], clock::millis() + timeout_ms).await?;
    wait_ack(i).await
}

pub async fn send(
    owner: u64,
    handle: u64,
    peer: SocketAddress,
    bytes: &[u8],
    timeout_ms: u64,
) -> Result<usize, i64> {
    let i = index(owner, handle)?;
    timeout(timeout_ms)?;
    if let Some(error) = unsafe { SOCKETS[i].error } {
        return Err(error);
    }
    let kind = unsafe { SOCKETS[i].kind };
    if kind == UDP {
        if bytes.len() > MAX_DATAGRAM {
            return Err(TOO_LARGE);
        }
        let peer = if peer == SocketAddress::default() {
            unsafe { SOCKETS[i].peer }
        } else {
            peer
        };
        valid_peer(peer)?;
        let hardware = net::resolve(peer.address, timeout_ms.max(1)).await?;
        let mut packet = [0; 8 + MAX_DATAGRAM];
        put_word(&mut packet, 0, unsafe { SOCKETS[i].port });
        put_word(&mut packet, 2, peer.port);
        put_word(&mut packet, 4, (8 + bytes.len()) as u16);
        packet[8..8 + bytes.len()].copy_from_slice(bytes);
        let sum = net::transport_checksum(
            net::local_address(),
            peer.address,
            17,
            &packet[..8 + bytes.len()],
        );
        put_word(&mut packet, 6, if sum == 0 { 0xffff } else { sum });
        net::send_ipv4_wait(peer.address, hardware, 17, &packet[..8 + bytes.len()]).await?;
        return Ok(bytes.len());
    }
    if peer != SocketAddress::default() {
        return Err(INVALID);
    }
    unsafe {
        let s = &SOCKETS[i];
        if let Some(error) = s.error {
            return Err(error);
        }
        if !s.connected || s.closing || s.write_closed {
            return Err(NOT_CONNECTED);
        }
    }
    if timeout_ms == 0 && !bytes.is_empty() {
        return Err(WOULD_BLOCK);
    }
    let deadline = clock::millis() + timeout_ms;
    let mut sent = 0;
    while sent < bytes.len() {
        if crate::process::cancelling() {
            return Err(CONNECTION_RESET);
        }
        net::poll();
        let size = unsafe {
            let s = &SOCKETS[i];
            if let Some(error) = s.error {
                return if sent == 0 { Err(error) } else { Ok(sent) };
            }
            (bytes.len() - sent)
                .min(s.peer_mss)
                .min(s.peer_window as usize)
        };
        if clock::millis() >= deadline {
            return if sent == 0 { Err(TIMED_OUT) } else { Ok(sent) };
        }
        if size == 0 {
            crate::jobs::device_wait(crate::irq::NETWORK, 10).await;
            continue;
        }
        queue_wait(i, PSH | ACK, &bytes[sent..sent + size], deadline).await?;
        match wait_ack(i).await {
            Ok(()) => sent += size,
            Err(error) => return if sent == 0 { Err(error) } else { Ok(sent) },
        }
    }
    Ok(sent)
}

pub async fn recv(
    owner: u64,
    handle: u64,
    output: &mut [u8],
    timeout_ms: u64,
) -> Result<(usize, SocketAddress), i64> {
    let i = index(owner, handle)?;
    timeout(timeout_ms)?;
    if output.is_empty() {
        return Err(INVALID);
    }
    let deadline = clock::millis() + timeout_ms;
    loop {
        if crate::process::cancelling() {
            return Err(CONNECTION_RESET);
        }
        net::poll();
        let result = unsafe {
            let s = &mut SOCKETS[i];
            if s.kind == UDP && s.queued != 0 {
                let d = &s.datagrams[s.head];
                if output.len() < d.length {
                    return Err(TOO_LARGE);
                }
                output[..d.length].copy_from_slice(&d.data[..d.length]);
                let result = (d.length, d.peer);
                s.head = (s.head + 1) % s.datagrams.len();
                s.queued -= 1;
                return Ok(result);
            }
            if s.kind == TCP && s.length != 0 {
                let length = output.len().min(s.length);
                output[..length].copy_from_slice(&s.data[..length]);
                s.data.copy_within(length..s.length, 0);
                s.length -= length;
                Some((length, s.peer))
            } else {
                if let Some(error) = s.error {
                    return Err(error);
                }
                if s.kind == TCP {
                    if !s.connected {
                        return Err(NOT_CONNECTED);
                    }
                    if s.eof {
                        return Ok((0, s.peer));
                    }
                }
                None
            }
        };
        if let Some(result) = result {
            if !unsafe { SOCKETS[i].eof } {
                emit_wait(i, false).await?;
            }
            return Ok(result);
        }
        if timeout_ms == 0 {
            return Err(WOULD_BLOCK);
        }
        if clock::millis() >= deadline {
            return Err(TIMED_OUT);
        }
        crate::jobs::device_wait(crate::irq::NETWORK, 10).await;
    }
}

fn abort(i: usize) {
    let handle = unsafe { SOCKETS[i].handle };
    if unsafe { SOCKETS[i].backlog != 0 } {
        let children = unsafe { SOCKETS.each_ref().map(|s| s.listener == handle) };
        for (child, pending) in children.into_iter().enumerate() {
            if pending {
                abort(child);
            }
        }
    }
    let active = unsafe {
        SOCKETS[i].kind == TCP
            && SOCKETS[i].error != Some(NETWORK_DOWN)
            && (SOCKETS[i].connected || SOCKETS[i].connecting)
    };
    if active {
        let mut packet = segment(i, false);
        packet.flags = RST | ACK;
        if let Err(error) = transmit(&packet) {
            log!("network: socket cleanup failed ({})\n", error);
        }
    }
    unsafe {
        SOCKETS[i] = Socket::EMPTY;
    }
}

pub async fn shutdown_write(owner: u64, handle: u64, timeout_ms: u64) -> Result<(), i64> {
    let i = index(owner, handle)?;
    timeout(timeout_ms)?;
    let s = unsafe { &SOCKETS[i] };
    if s.kind != TCP || !s.connected || s.closing {
        return Err(NOT_CONNECTED);
    }
    if s.write_closed {
        return Ok(());
    }
    if let Some(error) = s.error {
        return Err(error);
    }
    if timeout_ms == 0 {
        return Err(WOULD_BLOCK);
    }
    // Keep receive buffers and the socket handle alive after sending our FIN.
    unsafe {
        SOCKETS[i].write_closed = true;
    }
    queue_wait(i, FIN | ACK, &[], clock::millis() + timeout_ms).await?;
    wait_ack(i).await
}

pub async fn close(owner: u64, handle: u64, timeout_ms: u64) -> Result<(), i64> {
    let i = index(owner, handle)?;
    timeout(timeout_ms)?;
    if timeout_ms == 0 || unsafe { SOCKETS[i].backlog != 0 } {
        abort(i);
        return Ok(());
    }
    let send_fin = unsafe { !SOCKETS[i].write_closed };
    let orderly = unsafe {
        let s = &mut SOCKETS[i];
        s.length = 0;
        s.closing = true;
        s.kind == TCP && s.connected && s.error.is_none()
    };
    let result = if orderly {
        async {
            let deadline = clock::millis() + timeout_ms;
            if send_fin {
                queue_wait(i, FIN | ACK, &[], deadline).await?;
                wait_ack(i).await?;
            }
            loop {
                if crate::process::cancelling() {
                    return Err(CONNECTION_RESET);
                }
                net::poll();
                unsafe {
                    if let Some(error) = SOCKETS[i].error {
                        return Err(error);
                    }
                    if SOCKETS[i].eof {
                        return Ok(());
                    }
                }
                if clock::millis() >= deadline {
                    return Err(TIMED_OUT);
                }
                crate::jobs::device_wait(crate::irq::NETWORK, 10).await;
            }
        }
        .await
    } else {
        Ok(())
    };
    if result.is_err() {
        abort(i);
    } else {
        unsafe {
            SOCKETS[i] = Socket::EMPTY;
        }
    }
    result
}

pub fn release(owner: u64) {
    let owned = unsafe { SOCKETS.each_ref().map(|s| s.owner == owner) };
    for (i, owned) in owned.into_iter().enumerate() {
        if owned {
            abort(i);
        }
    }
}

pub fn receive(source: [u8; 4], hardware: [u8; 6], protocol: u8, packet: &[u8]) -> Result<(), i64> {
    if protocol == 17 {
        return receive_udp(source, packet);
    }
    receive_tcp(source, hardware, packet)
}

fn receive_udp(source: [u8; 4], packet: &[u8]) -> Result<(), i64> {
    if packet.len() < 8 {
        return Err(INVALID);
    }
    let length = word(packet, 4) as usize;
    if length < 8
        || length != packet.len()
        || word(packet, 6) != 0
            && net::transport_checksum(source, net::local_address(), 17, packet) != 0
    {
        return Err(INVALID);
    }
    let peer = SocketAddress::new(source, word(packet, 0));
    if peer.port == 0 {
        return Err(INVALID);
    }
    unsafe {
        if let Some(s) = SOCKETS.iter_mut().find(|s| {
            s.owner != 0
                && s.kind == UDP
                && s.port == word(packet, 2)
                && (!s.connected || s.peer == peer)
        }) {
            if s.queued == s.datagrams.len() {
                return Err(NO_MEMORY);
            }
            let d = &mut s.datagrams[(s.head + s.queued) % 4];
            d.peer = peer;
            d.length = length - 8;
            d.data[..d.length].copy_from_slice(&packet[8..]);
            s.queued += 1;
        }
    }
    Ok(())
}

fn receive_tcp(source: [u8; 4], hardware: [u8; 6], packet: &[u8]) -> Result<(), i64> {
    if packet.len() < 20 || net::transport_checksum(source, net::local_address(), 6, packet) != 0 {
        return Err(INVALID);
    }
    let header = (packet[12] >> 4) as usize * 4;
    if header < 20
        || header > packet.len()
        || packet[12] & 15 != 0
        || word(packet, 0) == 0
        || word(packet, 2) == 0
    {
        return Err(INVALID);
    }
    let sequence = u32::from_be_bytes(packet[4..8].try_into().expect("TCP sequence"));
    let acknowledgement = u32::from_be_bytes(packet[8..12].try_into().expect("TCP ACK"));
    let flags = packet[13];
    let payload = &packet[header..];
    let peer = SocketAddress::new(source, word(packet, 0));
    let mut mss = MSS;
    let mut offset = 20;
    while offset < header {
        match packet[offset] {
            0 => break,
            1 => offset += 1,
            kind => {
                if offset + 2 > header {
                    return Err(INVALID);
                }
                let size = packet[offset + 1] as usize;
                if size < 2 || offset + size > header {
                    return Err(INVALID);
                }
                if kind == 2 {
                    if size != 4 || word(packet, offset + 2) == 0 {
                        return Err(INVALID);
                    }
                    mss = MSS.min(word(packet, offset + 2) as usize);
                }
                offset += size;
            }
        }
    }
    let i = unsafe {
        SOCKETS.iter().position(|s| {
            s.owner != 0
                && s.kind == TCP
                && (s.connected || s.connecting)
                && s.port == word(packet, 2)
                && s.peer == peer
        })
    };
    let Some(i) = i else {
        let listener = unsafe {
            SOCKETS
                .iter()
                .position(|s| s.owner != 0 && s.backlog != 0 && s.port == word(packet, 2))
        };
        if let Some(listener) = listener {
            if flags == SYN && payload.is_empty() {
                match passive_open(listener, peer, hardware, sequence, word(packet, 14), mss) {
                    Ok(()) => return Ok(()),
                    Err(NO_SOCKETS) => {}
                    Err(error) => return Err(error),
                }
            }
        }
        if flags & RST == 0 {
            let reply = Segment {
                peer,
                hardware,
                port: word(packet, 2),
                sequence: if flags & ACK != 0 { acknowledgement } else { 0 },
                acknowledgement: sequence.wrapping_add(
                    payload.len() as u32
                        + u32::from(flags & SYN != 0)
                        + u32::from(flags & FIN != 0),
                ),
                flags: if flags & ACK != 0 { RST } else { RST | ACK },
                window: 0,
                data: [0; MSS],
                length: 0,
            };
            transmit(&reply)?;
        }
        return Ok(());
    };
    let expired =
        unsafe { SOCKETS[i].listener != 0 && clock::millis() >= SOCKETS[i].pending_deadline };
    if expired {
        abort(i);
        return Err(TIMED_OUT);
    }
    let passive = unsafe { SOCKETS[i].connecting && SOCKETS[i].listener != 0 };
    if passive {
        let (receive_next, send_next) = unsafe { (SOCKETS[i].receive_next, SOCKETS[i].send_next) };
        if flags == SYN && payload.is_empty() && sequence.wrapping_add(1) == receive_next {
            return emit(i, true);
        }
        if flags & RST != 0 {
            if sequence == receive_next {
                unsafe { SOCKETS[i] = Socket::EMPTY };
            }
            return Ok(());
        }
        if flags & (SYN | ACK) != ACK || acknowledgement != send_next || sequence != receive_next {
            return Err(INVALID);
        }
        unsafe {
            let s = &mut SOCKETS[i];
            s.connecting = false;
            s.connected = true;
            s.tx_active = false;
            s.pending_deadline = clock::millis() + 5000;
        }
    }
    let acknowledge = unsafe {
        let s = &mut SOCKETS[i];
        if s.connecting {
            if flags & RST != 0 && flags & ACK != 0 && acknowledgement == s.send_next {
                s.error = Some(CONNECTION_REFUSED);
                s.tx_active = false;
                return Ok(());
            }
            if flags & (SYN | ACK | RST | FIN) != SYN | ACK
                || acknowledgement != s.send_next
                || !payload.is_empty()
            {
                return Err(INVALID);
            }
            s.receive_next = sequence.wrapping_add(1);
            s.send_unacked = acknowledgement;
            s.peer_window = word(packet, 14);
            s.peer_mss = mss;
            s.tx_active = false;
            s.connecting = false;
            s.connected = true;
            true
        } else {
            if flags & RST != 0 {
                if sequence == s.receive_next {
                    s.error = Some(CONNECTION_RESET);
                    s.tx_active = false;
                }
                return Ok(());
            }
            if flags & SYN != 0 {
                return emit(i, false);
            }
            if flags & ACK == 0 {
                return Err(INVALID);
            }
            if acknowledgement.wrapping_sub(s.send_unacked)
                <= s.send_next.wrapping_sub(s.send_unacked)
            {
                s.send_unacked = acknowledgement;
                if acknowledgement == s.send_next {
                    s.tx_active = false;
                }
            } else {
                return Err(INVALID);
            }
            let skipped = s.receive_next.wrapping_sub(sequence) as usize;
            if skipped > payload.len() {
                true
            } else {
                s.peer_window = word(packet, 14);
                let bytes = &payload[skipped..];
                if !s.eof && (s.closing || bytes.len() <= SOCKET_BUFFER - s.length) {
                    if !s.closing {
                        s.data[s.length..s.length + bytes.len()].copy_from_slice(bytes);
                        s.length += bytes.len();
                    }
                    s.receive_next = s.receive_next.wrapping_add(bytes.len() as u32);
                    if flags & FIN != 0
                        && sequence.wrapping_add(payload.len() as u32) == s.receive_next
                    {
                        s.receive_next = s.receive_next.wrapping_add(1);
                        s.eof = true;
                    }
                }
                !payload.is_empty() || flags & FIN != 0
            }
        }
    };
    if acknowledge {
        emit(i, false)?;
    }
    Ok(())
}

fn passive_open(
    listener: usize,
    peer: SocketAddress,
    hardware: [u8; 6],
    sequence: u32,
    window: u16,
    mss: usize,
) -> Result<(), i64> {
    let now = clock::millis();
    let i = unsafe {
        let parent = &SOCKETS[listener];
        if SOCKETS
            .iter()
            .filter(|s| s.listener == parent.handle)
            .count()
            >= parent.backlog
            || NEXT_HANDLE > i64::MAX as u64
        {
            return Err(NO_SOCKETS);
        }
        let i = SOCKETS
            .iter()
            .position(|s| s.owner == 0)
            .ok_or(NO_SOCKETS)?;
        let owner = parent.owner;
        let port = parent.port;
        let handle = parent.handle;
        SOCKETS[i] = Socket::EMPTY;
        let s = &mut SOCKETS[i];
        s.owner = owner;
        s.handle = NEXT_HANDLE;
        NEXT_HANDLE += 1;
        s.kind = TCP;
        s.port = port;
        s.address = net::local_address();
        s.peer = peer;
        s.hardware = hardware;
        s.connecting = true;
        s.listener = handle;
        s.pending_deadline = now + 3000;
        s.receive_next = sequence.wrapping_add(1);
        s.send_next = (now as u32)
            .wrapping_mul(65537)
            .wrapping_add(s.handle as u32);
        s.send_unacked = s.send_next;
        s.peer_window = window;
        s.peer_mss = mss;
        i
    };
    if let Err(error) = queue(i, SYN | ACK, &[], now + 3000) {
        abort(i);
        return Err(error);
    }
    Ok(())
}
