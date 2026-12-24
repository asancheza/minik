use crate::{
    network_info, Ipv4, Result, Socket, SocketAddress, DNS_ERROR, DNS_NOT_FOUND, INVALID, TCP,
    TOO_LARGE, UDP,
};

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
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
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

fn query(name: &Name, identifier: u16, output: &mut [u8; 512]) -> usize {
    output[..2].copy_from_slice(&identifier.to_be_bytes());
    output[2] = 1;
    output[5] = 1;
    let mut offset = 12;
    for label in name.bytes[..name.length].split(|b| *b == b'.') {
        output[offset] = label.len() as u8;
        offset += 1;
        output[offset..offset + label.len()].copy_from_slice(label);
        offset += label.len();
    }
    output[offset..offset + 5].copy_from_slice(&[0, 0, 1, 0, 1]);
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
    let length = query(&name, identifier, &mut request);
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
