use crate::{
    network_info, Ipv4, Result, Socket, SocketAddress, DNS_ERROR, DNS_NOT_FOUND, INVALID, TCP,
    TOO_LARGE, UDP,
};
use core::fmt::Write;

const RESPONSE_LIMIT: usize = 4096;

fn word(data: &[u8], offset: usize) -> Result<u16> {
    let bytes = data
        .get(offset..offset.checked_add(2).ok_or(DNS_ERROR)?)
        .ok_or(DNS_ERROR)?;
    Ok(u16::from_be_bytes([bytes[0], bytes[1]]))
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Name {
    bytes: [u8; 253],
    length: usize,
}

impl Name {
    const EMPTY: Self = Self {
        bytes: [0; 253],
        length: 0,
    };

    fn host(text: &str) -> Result<Self> {
        Self::parse(text, false)
    }

    fn parse(text: &str, service: bool) -> Result<Self> {
        if service && text == "." {
            return Ok(Self::EMPTY);
        }
        let text = text.strip_suffix('.').unwrap_or(text);
        if text.is_empty() || text.len() > 253 {
            return Err(INVALID);
        }
        for label in text.split('.') {
            if label.is_empty()
                || label.len() > 63
                || label.starts_with('-')
                || label.ends_with('-')
                || !label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || service && b == b'_')
            {
                return Err(INVALID);
            }
        }
        let mut name = Self::EMPTY;
        name.length = text.len();
        for (out, byte) in name.bytes.iter_mut().zip(text.bytes()) {
            *out = byte.to_ascii_lowercase();
        }
        Ok(name)
    }
}

fn read_name(data: &[u8], position: &mut usize) -> Result<Name> {
    let mut name = Name::EMPTY;
    let mut cursor = *position;
    let mut jumped = false;
    for _ in 0..128 {
        let length = *data.get(cursor).ok_or(DNS_ERROR)?;
        if length & 0xc0 == 0xc0 {
            let pointer = (word(data, cursor)? & 0x3fff) as usize;
            if pointer >= cursor {
                return Err(DNS_ERROR);
            }
            if !jumped {
                *position = cursor + 2;
                jumped = true;
            }
            cursor = pointer;
            continue;
        }
        if length & 0xc0 != 0 {
            return Err(DNS_ERROR);
        }
        cursor += 1;
        if length == 0 {
            if !jumped {
                *position = cursor;
            }
            return Ok(name);
        }
        let label = data
            .get(cursor..cursor + length as usize)
            .ok_or(DNS_ERROR)?;
        if name.length != 0 {
            if name.length == name.bytes.len() {
                return Err(DNS_ERROR);
            }
            name.bytes[name.length] = b'.';
            name.length += 1;
        }
        let end = name.length + label.len();
        let output = name.bytes.get_mut(name.length..end).ok_or(DNS_ERROR)?;
        for (out, byte) in output.iter_mut().zip(label) {
            *out = byte.to_ascii_lowercase();
        }
        name.length = end;
        cursor += label.len();
    }
    Err(DNS_ERROR)
}

fn query(name: &Name, identifier: u16, kind: u16, output: &mut [u8; 512]) -> usize {
    output[..2].copy_from_slice(&identifier.to_be_bytes());
    output[2] = 1;
    output[5] = 1;
    let mut offset = 12;
    for label in name.bytes[..name.length]
        .split(|b| *b == b'.')
        .filter(|label| !label.is_empty())
    {
        output[offset] = label.len() as u8;
        offset += 1;
        output[offset..offset + label.len()].copy_from_slice(label);
        offset += label.len();
    }
    output[offset..offset + 5].copy_from_slice(&[0, (kind >> 8) as u8, kind as u8, 0, 1]);
    offset + 5
}

fn response(data: &[u8], identifier: u16, name: Name) -> Result<Option<Ipv4>> {
    if data.len() < 12 || word(data, 0)? != identifier {
        return Err(DNS_ERROR);
    }
    let flags = word(data, 2)?;
    if flags & 0xf800 != 0x8000 || word(data, 4)? != 1 {
        return Err(DNS_ERROR);
    }
    let mut position = 12;
    if read_name(data, &mut position)? != name
        || word(data, position)? != 1
        || word(data, position + 2)? != 1
    {
        return Err(DNS_ERROR);
    }
    position += 4;
    match flags & 15 {
        0 => {}
        3 => return Err(DNS_NOT_FOUND),
        _ => return Err(DNS_ERROR),
    }
    if flags & 0x0200 != 0 {
        return Ok(None);
    }
    let count = word(data, 6)? as usize;
    if count > 64 {
        return Err(TOO_LARGE);
    }
    let start = position;
    let mut current = name;
    for _ in 0..8 {
        position = start;
        let mut alias = None;
        for _ in 0..count {
            let owner = read_name(data, &mut position)?;
            let kind = word(data, position)?;
            let class = word(data, position + 2)?;
            let length = word(data, position + 8)? as usize;
            position += 10;
            let end = position.checked_add(length).ok_or(DNS_ERROR)?;
            let record = data.get(position..end).ok_or(DNS_ERROR)?;
            if class == 1 && owner == current {
                if kind == 1 {
                    if length != 4 {
                        return Err(DNS_ERROR);
                    }
                    return Ok(Some(Ipv4([record[0], record[1], record[2], record[3]])));
                }
                if kind == 5 {
                    let mut cursor = position;
                    let target = read_name(data, &mut cursor)?;
                    if cursor != end {
                        return Err(DNS_ERROR);
                    }
                    alias = Some(target);
                }
            }
            position = end;
        }
        current = alias.ok_or(DNS_NOT_FOUND)?;
    }
    Err(DNS_ERROR)
}

pub fn resolve(host: &str) -> Result<Ipv4> {
    if let Ok(ip) = Ipv4::parse(host) {
        return Ok(ip);
    }
    if host.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return Err(INVALID);
    }
    resolve_at(host, SocketAddress::new(network_info()?.dns, 53))
}

pub fn resolve_at(host: &str, server: SocketAddress) -> Result<Ipv4> {
    let name = Name::host(host)?;
    let socket = Socket::new(UDP)?;
    socket.connect(server, 1000)?;
    let identifier = socket.handle() as u16 ^ 0x4d4b;
    let mut request = [0; 512];
    let length = query(&name, identifier, 1, &mut request);
    let mut answer = [0; RESPONSE_LIMIT];
    let mut received = None;
    for _ in 0..3 {
        socket.send(&request[..length], 1000)?;
        match socket.recv(&mut answer, 1000) {
            Ok(size) => {
                if word(&answer[..size], 0)? != identifier {
                    continue;
                }
                received = Some(size);
                break;
            }
            Err(crate::TIMED_OUT) => continue,
            Err(error) => return Err(error),
        }
    }
    let size = received.ok_or(crate::TIMED_OUT)?;
    let parsed = response(&answer[..size], identifier, name)?;
    socket.close()?;
    if let Some(ip) = parsed {
        return Ok(ip);
    }
    let socket = Socket::new(TCP)?;
    socket.connect(server, 3000)?;
    socket.send_all(&(length as u16).to_be_bytes(), 3000)?;
    socket.send_all(&request[..length], 3000)?;
    let mut prefix = [0; 2];
    socket.recv_exact(&mut prefix, 3000)?;
    let length = u16::from_be_bytes(prefix) as usize;
    if length > answer.len() {
        return Err(TOO_LARGE);
    }
    socket.recv_exact(&mut answer[..length], 3000)?;
    let result = response(&answer[..length], identifier, name)?.ok_or(DNS_ERROR)?;
    socket.close()?;
    Ok(result)
}

pub fn record_type(text: &str) -> Result<u16> {
    for (name, kind) in [
        ("A", 1),
        ("NS", 2),
        ("CNAME", 5),
        ("SOA", 6),
        ("PTR", 12),
        ("MX", 15),
        ("TXT", 16),
        ("AAAA", 28),
        ("SRV", 33),
        ("CAA", 257),
    ] {
        if name.eq_ignore_ascii_case(text) {
            return Ok(kind);
        }
    }
    Err(INVALID)
}

pub fn type_name(kind: u16) -> &'static str {
    match kind {
        1 => "A",
        2 => "NS",
        5 => "CNAME",
        6 => "SOA",
        12 => "PTR",
        15 => "MX",
        16 => "TXT",
        28 => "AAAA",
        33 => "SRV",
        257 => "CAA",
        _ => "UNKNOWN",
    }
}

pub struct QueryReply {
    bytes: [u8; RESPONSE_LIMIT],
    length: usize,
    pub tcp: bool,
    pub elapsed_ms: u64,
}

pub struct Record {
    pub owner: crate::buffer::Buffer<253>,
    pub value: crate::buffer::Buffer<1024>,
    pub kind: u16,
    pub class: u16,
    pub ttl: u32,
    pub section: &'static str,
}

fn name_text(name: Name) -> Result<crate::buffer::Buffer<253>> {
    let mut output = crate::buffer::Buffer::default();
    for byte in &name.bytes[..name.length] {
        if !matches!(*byte, 0x21..=0x7e) || matches!(*byte, b'\\' | b'"') {
            return Err(DNS_ERROR);
        }
        output.write_char(*byte as char).map_err(|_| TOO_LARGE)?;
    }
    if name.length == 0 {
        output.write_char('.').map_err(|_| TOO_LARGE)?;
    }
    Ok(output)
}

fn number(data: &[u8], offset: usize) -> Result<u32> {
    let value = data.get(offset..offset + 4).ok_or(DNS_ERROR)?;
    Ok(u32::from_be_bytes(value.try_into().map_err(|_| DNS_ERROR)?))
}

impl QueryReply {
    pub fn rcode(&self) -> u8 {
        self.bytes[3] & 15
    }
    pub fn flags(&self) -> u16 {
        u16::from_be_bytes([self.bytes[2], self.bytes[3]])
    }
    pub fn size(&self) -> usize {
        self.length
    }

    pub fn records(&self, mut visit: impl FnMut(Record) -> Result<()>) -> Result<()> {
        let data = &self.bytes[..self.length];
        let mut position = 12;
        read_name(data, &mut position)?;
        position += 4;
        for (offset, section) in [(6, "ANSWER"), (8, "AUTHORITY"), (10, "ADDITIONAL")] {
            let count = word(data, offset)? as usize;
            if count > 128 {
                return Err(TOO_LARGE);
            }
            for _ in 0..count {
                let owner = name_text(read_name(data, &mut position)?)?;
                let kind = word(data, position)?;
                let class = word(data, position + 2)?;
                let ttl = number(data, position + 4)?;
                let length = word(data, position + 8)? as usize;
                position += 10;
                let end = position.checked_add(length).ok_or(DNS_ERROR)?;
                let payload = data.get(position..end).ok_or(DNS_ERROR)?;
                let mut value = crate::buffer::Buffer::<1024>::default();
                let formatted = (|| -> core::fmt::Result {
                    match kind {
                        1 if length == 4 => write!(
                            value,
                            "{}.{}.{}.{}",
                            payload[0], payload[1], payload[2], payload[3]
                        )?,
                        28 if length == 16 => {
                            for (index, group) in payload.chunks_exact(2).enumerate() {
                                if index != 0 {
                                    value.write_char(':')?;
                                }
                                write!(value, "{:x}", u16::from_be_bytes([group[0], group[1]]))?;
                            }
                        }
                        2 | 5 | 12 | 15 | 33 | 6 => {
                            let mut cursor = position;
                            if kind == 15 || kind == 33 {
                                let words = if kind == 33 { 3 } else { 1 };
                                for _ in 0..words {
                                    if cursor + 2 > end {
                                        return Err(core::fmt::Error);
                                    }
                                    write!(
                                        value,
                                        "{} ",
                                        word(data, cursor).map_err(|_| core::fmt::Error)?
                                    )?;
                                    cursor += 2;
                                }
                            }
                            let name = name_text(
                                read_name(data, &mut cursor).map_err(|_| core::fmt::Error)?,
                            )
                            .map_err(|_| core::fmt::Error)?;
                            value.write_str(name.text())?;
                            if kind == 6 {
                                value.write_char(' ')?;
                                let mailbox = name_text(
                                    read_name(data, &mut cursor).map_err(|_| core::fmt::Error)?,
                                )
                                .map_err(|_| core::fmt::Error)?;
                                value.write_str(mailbox.text())?;
                                for _ in 0..5 {
                                    if cursor + 4 > end {
                                        return Err(core::fmt::Error);
                                    }
                                    write!(
                                        value,
                                        " {}",
                                        number(data, cursor).map_err(|_| core::fmt::Error)?
                                    )?;
                                    cursor += 4;
                                }
                            }
                            if cursor != end {
                                return Err(core::fmt::Error);
                            }
                        }
                        16 => {
                            let mut cursor = 0;
                            while cursor < payload.len() {
                                let count = payload[cursor] as usize;
                                cursor += 1;
                                let text = payload
                                    .get(cursor..cursor + count)
                                    .ok_or(core::fmt::Error)?;
                                if cursor > 1 {
                                    value.write_char(' ')?;
                                }
                                value.write_char('"')?;
                                for byte in text {
                                    if (0x20..=0x7e).contains(byte)
                                        && !matches!(*byte, b'\\' | b'"')
                                    {
                                        value.write_char(*byte as char)?;
                                    } else {
                                        write!(value, "\\{:03}", byte)?;
                                    }
                                }
                                value.write_char('"')?;
                                cursor += count;
                            }
                        }
                        1 | 28 => return Err(core::fmt::Error),
                        _ => {
                            write!(value, "\\# {} ", length)?;
                            for byte in payload {
                                write!(value, "{:02x}", byte)?;
                            }
                        }
                    }
                    Ok(())
                })();
                formatted.map_err(|_| DNS_ERROR)?;
                visit(Record {
                    owner,
                    value,
                    kind,
                    class,
                    ttl,
                    section,
                })?;
                position = end;
            }
        }
        if position != data.len() {
            return Err(DNS_ERROR);
        }
        Ok(())
    }
}

pub fn query_records(
    host: &str,
    kind: u16,
    server: SocketAddress,
    force_tcp: bool,
) -> Result<QueryReply> {
    if kind == 0 || server.port == 0 {
        return Err(INVALID);
    }
    let started = crate::monotonic_ms()?;
    let name = Name::parse(host, true)?;
    let mut response = QueryReply {
        bytes: [0; RESPONSE_LIMIT],
        length: 0,
        tcp: force_tcp,
        elapsed_ms: 0,
    };
    let socket = Socket::new(if force_tcp { TCP } else { UDP })?;
    socket.connect(server, 3000)?;
    let identifier = socket.handle() as u16 ^ 0x4d4b;
    let mut request = [0; 512];
    let length = query(&name, identifier, kind, &mut request);
    let socket = if !force_tcp {
        let mut received = false;
        for _ in 0..3 {
            socket.send(&request[..length], 1000)?;
            match socket.recv(&mut response.bytes, 1000) {
                Ok(size) => {
                    if word(&response.bytes[..size], 0)? != identifier {
                        continue;
                    }
                    response.length = size;
                    received = true;
                    break;
                }
                Err(crate::TIMED_OUT) => {}
                Err(error) => return Err(error),
            }
        }
        if !received {
            return Err(crate::TIMED_OUT);
        }
        validate_question(&response.bytes[..response.length], identifier, name, kind)?;
        if response.flags() & 0x200 == 0 {
            socket.close()?;
            response.records(|_| Ok(()))?;
            response.elapsed_ms = crate::monotonic_ms()?.saturating_sub(started);
            return Ok(response);
        }
        socket.close()?;
        response.tcp = true;
        let tcp = Socket::new(TCP)?;
        tcp.connect(server, 3000)?;
        tcp
    } else {
        socket
    };
    socket.send_all(&(length as u16).to_be_bytes(), 3000)?;
    socket.send_all(&request[..length], 3000)?;
    let mut prefix = [0; 2];
    socket.recv_exact(&mut prefix, 3000)?;
    response.length = u16::from_be_bytes(prefix) as usize;
    if response.length > RESPONSE_LIMIT {
        return Err(TOO_LARGE);
    }
    socket.recv_exact(&mut response.bytes[..response.length], 3000)?;
    validate_question(&response.bytes[..response.length], identifier, name, kind)?;
    if response.flags() & 0x200 != 0 {
        return Err(DNS_ERROR);
    }
    socket.close()?;
    response.records(|_| Ok(()))?;
    response.elapsed_ms = crate::monotonic_ms()?.saturating_sub(started);
    Ok(response)
}

fn validate_question(data: &[u8], identifier: u16, name: Name, kind: u16) -> Result<()> {
    if data.len() < 12
        || word(data, 0)? != identifier
        || word(data, 2)? & 0xf800 != 0x8000
        || word(data, 4)? != 1
    {
        return Err(DNS_ERROR);
    }
    let mut position = 12;
    if read_name(data, &mut position)? != name
        || word(data, position)? != kind
        || word(data, position + 2)? != 1
    {
        return Err(DNS_ERROR);
    }
    Ok(())
}
