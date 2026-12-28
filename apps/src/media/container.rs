use super::Error;

fn append(output: &mut [u8], used: &mut usize, bytes: &[u8]) -> Result<(), Error> {
    let end = used.checked_add(bytes.len()).ok_or(Error::Limit)?;
    output
        .get_mut(*used..end)
        .ok_or(Error::Limit)?
        .copy_from_slice(bytes);
    *used = end;
    Ok(())
}

pub fn validate_sequence(bytes: &[u8]) -> Result<(), Error> {
    let mut dimensions = None;
    let mut pictures = 0;
    for i in 0..bytes.len().saturating_sub(7) {
        if bytes[i..i + 3] != [0, 0, 1] {
            continue;
        }
        if bytes[i + 3] == 0 {
            if !(1..=3).contains(&(bytes[i + 5] >> 3 & 7)) {
                return Err(Error::Format);
            }
            pictures += 1;
        }
        if bytes[i + 3] == 0xb5 {
            return Err(Error::Format);
        }
        if bytes[i + 3] != 0xb3 {
            continue;
        }
        let w = (bytes[i + 4] as u16) << 4 | (bytes[i + 5] as u16) >> 4;
        let h = ((bytes[i + 5] as u16) & 15) << 8 | bytes[i + 6] as u16;
        let rate = bytes[i + 7] & 15;
        if w == 0
            || h == 0
            || w > 320
            || h > 240
            || w & 1 != 0
            || h & 1 != 0
            || !(1..=8).contains(&rate)
        {
            return Err(Error::Format);
        }
        if dimensions.is_some_and(|d| d != (w, h, rate)) {
            return Err(Error::Format);
        }
        dimensions = Some((w, h, rate));
    }
    if dimensions.is_none() || pictures == 0 || pictures > 1800 {
        return Err(Error::Format);
    }
    Ok(())
}

fn pes_payload(packet: &[u8]) -> Result<&[u8], Error> {
    if packet.len() < 7 || packet[..3] != [0, 0, 1] {
        return Err(Error::Format);
    }
    let mut offset = 6;
    if packet[offset] & 0xc0 == 0x80 {
        offset = 9 + *packet.get(8).ok_or(Error::Format)? as usize;
    } else {
        while packet.get(offset) == Some(&0xff) {
            offset += 1;
        }
        if packet.get(offset).ok_or(Error::Format)? & 0xc0 == 0x40 {
            offset += 2;
        }
        let tag = *packet.get(offset).ok_or(Error::Format)?;
        offset += if tag & 0xf0 == 0x20 {
            5
        } else if tag & 0xf0 == 0x30 {
            10
        } else if tag == 0x0f {
            1
        } else {
            return Err(Error::Format);
        };
    }
    packet.get(offset..).ok_or(Error::Format)
}

/// Extract the one MP2 program-stream audio track. TS audio is not in this profile.
pub fn audio(bytes: &[u8], mut output: Option<&mut [u8]>) -> Result<usize, Error> {
    if !bytes.starts_with(&[0, 0, 1, 0xba]) {
        return Ok(0);
    }
    let (mut cursor, mut used) = (0usize, 0usize);
    while cursor < bytes.len() {
        let head = bytes.get(cursor..cursor + 4).ok_or(Error::Format)?;
        if head[..3] != [0, 0, 1] {
            return Err(Error::Format);
        }
        match head[3] {
            0xb9 => {
                cursor += 4;
                break;
            }
            0xba => {
                let tag = *bytes.get(cursor + 4).ok_or(Error::Format)?;
                let len = if tag & 0xf0 == 0x20 {
                    12
                } else if tag & 0xc0 == 0x40 {
                    14 + (*bytes.get(cursor + 13).ok_or(Error::Format)? & 7) as usize
                } else {
                    return Err(Error::Format);
                };
                cursor += len;
                if cursor > bytes.len() {
                    return Err(Error::Format);
                }
            }
            id => {
                let length = bytes.get(cursor + 4..cursor + 6).ok_or(Error::Format)?;
                let length = u16::from_be_bytes([length[0], length[1]]) as usize;
                if length == 0 {
                    return Err(Error::Format);
                }
                let end = cursor.checked_add(6 + length).ok_or(Error::Limit)?;
                let packet = bytes.get(cursor..end).ok_or(Error::Format)?;
                if id == 0xc0 {
                    let payload = pes_payload(packet)?;
                    if let Some(output) = output.as_deref_mut() {
                        append(output, &mut used, payload)?;
                    } else {
                        used = used.checked_add(payload.len()).ok_or(Error::Limit)?;
                    }
                } else if (0xc1..=0xdf).contains(&id) {
                    return Err(Error::Format);
                }
                cursor = end;
            }
        }
    }
    if cursor != bytes.len() {
        return Err(Error::Format);
    }
    Ok(used)
}

/// Extract the single MPEG-1 video stream. Audio is never mistaken for video.
pub fn video(bytes: &[u8], output: &mut [u8]) -> Result<usize, Error> {
    if bytes.first() == Some(&0x47) {
        return transport(bytes, output);
    }
    if bytes.starts_with(&[0, 0, 1, 0xb3]) {
        let mut used = 0;
        append(output, &mut used, bytes)?;
        return Ok(used);
    }
    let (mut cursor, mut used) = (0, 0);
    while cursor < bytes.len() {
        let head = bytes.get(cursor..cursor + 4).ok_or(Error::Format)?;
        if head[..3] != [0, 0, 1] {
            return Err(Error::Format);
        }
        let id = head[3];
        if id == 0xb9 {
            cursor += 4;
            break;
        }
        if id == 0xba {
            let tag = *bytes.get(cursor + 4).ok_or(Error::Format)?;
            let length = if tag & 0xf0 == 0x20 {
                12
            } else if tag & 0xc0 == 0x40 {
                14 + (*bytes.get(cursor + 13).ok_or(Error::Format)? & 7) as usize
            } else {
                return Err(Error::Format);
            };
            cursor += length;
            if cursor > bytes.len() {
                return Err(Error::Format);
            }
            continue;
        }
        let len = bytes.get(cursor + 4..cursor + 6).ok_or(Error::Format)?;
        let length = u16::from_be_bytes([len[0], len[1]]) as usize;
        if length == 0 {
            return Err(Error::Format);
        }
        let end = cursor.checked_add(6 + length).ok_or(Error::Limit)?;
        let packet = bytes.get(cursor..end).ok_or(Error::Format)?;
        if id == 0xe0 {
            append(output, &mut used, pes_payload(packet)?)?;
        } else if (0xe1..=0xef).contains(&id) {
            return Err(Error::Format);
        }
        cursor = end;
    }
    if used == 0 || cursor != bytes.len() {
        return Err(Error::Format);
    }
    Ok(used)
}

// HLS profile: 188-byte TS, one clear MPEG-1 video PID, repeated PAT/PMT,
// no discontinuities or packet loss. PMT stream_type 0x01 is required.
fn transport(bytes: &[u8], output: &mut [u8]) -> Result<usize, Error> {
    if bytes.len() % 188 != 0 {
        return Err(Error::Format);
    }
    let (mut pmt, mut video_pid, mut continuity, mut used) = (None, None, None, 0);
    let mut remaining = None;
    let mut started = false;
    for packet in bytes.chunks_exact(188) {
        if packet[0] != 0x47 || packet[1] & 0x80 != 0 || packet[3] & 0xc0 != 0 {
            return Err(Error::Format);
        }
        let pid = ((packet[1] as u16 & 31) << 8) | packet[2] as u16;
        let start = packet[1] & 0x40 != 0;
        let control = (packet[3] >> 4) & 3;
        if control == 0 {
            return Err(Error::Format);
        }
        let mut offset = 4;
        if control & 2 != 0 {
            if packet[4] != 0 && packet[5] & 0x80 != 0 {
                return Err(Error::Format);
            }
            offset += 1 + packet[4] as usize;
        }
        if offset > 188 {
            return Err(Error::Format);
        }
        if control & 1 == 0 || offset == 188 {
            continue;
        }
        let payload = &packet[offset..];
        if pid == 0 || Some(pid) == pmt {
            if !start {
                return Err(Error::Format);
            }
            let table = payload
                .get(1 + payload[0] as usize..)
                .ok_or(Error::Format)?;
            if table.len() < 12 {
                return Err(Error::Format);
            }
            let end = 3 + (((table[1] & 15) as usize) << 8 | table[2] as usize);
            let section = table.get(..end).ok_or(Error::Format)?;
            if crc(section) != 0 {
                return Err(Error::Format);
            }
            if pid == 0 {
                if section[0] != 0 || end < 16 {
                    return Err(Error::Format);
                }
                let program = &section[8..end - 4];
                if program.len() != 4 || program[..2] == [0, 0] {
                    return Err(Error::Format);
                }
                pmt = Some(((program[2] as u16 & 31) << 8) | program[3] as u16);
            } else {
                if section[0] != 2 || end < 16 {
                    return Err(Error::Format);
                }
                let mut at = 12 + (((section[10] & 15) as usize) << 8 | section[11] as usize);
                while at < end - 4 {
                    let stream = section.get(at..at + 5).ok_or(Error::Format)?;
                    if stream[0] == 1 {
                        let found = ((stream[1] as u16 & 31) << 8) | stream[2] as u16;
                        if video_pid.is_some_and(|p| p != found) {
                            return Err(Error::Format);
                        }
                        video_pid = Some(found);
                    }
                    at += 5 + (((stream[3] & 15) as usize) << 8 | stream[4] as usize);
                }
                if at != end - 4 {
                    return Err(Error::Format);
                }
            }
        } else if Some(pid) == video_pid {
            let cc = packet[3] & 15;
            if continuity.is_some_and(|old| cc != (old + 1) & 15) {
                return Err(Error::Format);
            }
            continuity = Some(cc);
            let data = if start {
                if payload.len() < 7 {
                    return Err(Error::Format);
                }
                if remaining.is_some_and(|left| left != 0) {
                    return Err(Error::Format);
                }
                if payload.get(3) != Some(&0xe0) {
                    return Err(Error::Format);
                }
                let len = u16::from_be_bytes([payload[4], payload[5]]) as usize;
                let data = pes_payload(payload)?;
                started = true;
                let header = payload.len() - data.len() - 6;
                remaining = if len == 0 {
                    None
                } else {
                    Some(len.checked_sub(header).ok_or(Error::Format)?)
                };
                data
            } else {
                if !started {
                    return Err(Error::Format);
                }
                payload
            };
            let n = remaining.map_or(data.len(), |left| left.min(data.len()));
            append(output, &mut used, &data[..n])?;
            if let Some(left) = remaining.as_mut() {
                *left -= n;
            }
        }
    }
    if used == 0 || remaining.is_some_and(|left| left != 0) {
        return Err(Error::Format);
    }
    let first_picture = output[..used]
        .windows(6)
        .find(|b| b[..4] == [0, 0, 1, 0])
        .ok_or(Error::Format)?;
    if first_picture[5] >> 3 & 7 != 1 {
        return Err(Error::Format);
    }
    Ok(used)
}
fn crc(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for byte in bytes {
        crc ^= (*byte as u32) << 24;
        for _ in 0..8 {
            crc = if crc & 0x8000_0000 != 0 {
                crc << 1 ^ 0x04c1_1db7
            } else {
                crc << 1
            };
        }
    }
    crc
}
