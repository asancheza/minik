//! Bounded BOOTP/DHCP decoding, independent of driver and scheduler state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reply {
    pub kind: u8,
    pub address: [u8; 4],
    pub server: [u8; 4],
    pub mask: [u8; 4],
    pub router: [u8; 4],
    pub dns: [u8; 4],
    pub seconds: u32,
    pub renew: u32,
    pub rebind: u32,
}

pub fn host(ip: [u8; 4]) -> bool {
    ip[0] != 0 && ip[0] != 127 && ip[0] < 224 && ip != [255; 4]
}

pub fn valid_static(ip: [u8; 4], mask: [u8; 4], router: [u8; 4], dns: [u8; 4]) -> bool {
    let mask = u32::from_be_bytes(mask);
    let suffix = !mask;
    let value = u32::from_be_bytes(ip);
    let usable = |address: [u8; 4]| {
        let address = u32::from_be_bytes(address);
        suffix <= 1 || address & suffix != 0 && address & suffix != suffix
    };
    host(ip)
        && mask != 0
        && suffix & suffix.wrapping_add(1) == 0
        && usable(ip)
        && (router == [0; 4]
            || host(router)
                && usable(router)
                && u32::from_be_bytes(router) & mask == value & mask
                && router != ip)
        && (dns == [0; 4] || host(dns))
}

pub fn valid_config(ip: [u8; 4], mask: [u8; 4], router: [u8; 4], dns: [u8; 4]) -> bool {
    let mask = u32::from_be_bytes(mask);
    let suffix = !mask;
    let ip = u32::from_be_bytes(ip);
    host(ip.to_be_bytes())
        && mask != 0
        && suffix > 1
        && suffix & suffix.wrapping_add(1) == 0
        && ip & suffix != 0
        && ip & suffix != suffix
        && host(router)
        && u32::from_be_bytes(router) & suffix != 0
        && u32::from_be_bytes(router) & suffix != suffix
        && u32::from_be_bytes(router) & mask == ip & mask
        && router != ip.to_be_bytes()
        && host(dns)
}

pub fn decode(packet: &[u8], xid: u32, mac: [u8; 6]) -> Result<Reply, ()> {
    if packet.len() < 241
        || packet.len() > 1472
        || packet[..3] != [2, 1, 6]
        || packet[4..8] != xid.to_be_bytes()
        || packet[28..34] != mac
        || packet[236..240] != [99, 130, 83, 99]
    {
        return Err(());
    }
    let mut reply = Reply {
        address: packet[16..20].try_into().map_err(|_| ())?,
        ..Reply::default()
    };
    let mut seen = [false; 256];
    let mut end = false;
    let mut offset = 240;
    while offset < packet.len() {
        let code = packet[offset] as usize;
        offset += 1;
        if code == 255 {
            end = true;
            break;
        }
        if code == 0 {
            continue;
        }
        let size = *packet.get(offset).ok_or(())? as usize;
        offset += 1;
        let value = packet.get(offset..offset + size).ok_or(())?;
        offset += size;
        match code {
            1 | 3 | 6 | 51 | 53 | 54 | 58 | 59 => {
                if seen[code] {
                    return Err(());
                }
                seen[code] = true;
                if code == 53 {
                    if size != 1 {
                        return Err(());
                    }
                    reply.kind = value[0];
                    continue;
                }
                if size < 4 || size % 4 != 0 || !matches!(code, 3 | 6) && size != 4 {
                    return Err(());
                }
                let first: [u8; 4] = value[..4].try_into().map_err(|_| ())?;
                match code {
                    1 => reply.mask = first,
                    3 => reply.router = first,
                    6 => reply.dns = first,
                    51 => reply.seconds = u32::from_be_bytes(first),
                    54 => reply.server = first,
                    58 => reply.renew = u32::from_be_bytes(first),
                    59 => reply.rebind = u32::from_be_bytes(first),
                    _ => unreachable!(),
                }
            }
            // Option overload requires decoding other BOOTP fields; not supported.
            52 => return Err(()),
            _ => {}
        }
    }
    if !end || !host(reply.server) {
        return Err(());
    }
    if reply.kind == 6 {
        return Ok(reply);
    }
    if !matches!(reply.kind, 2 | 5)
        || !valid_config(reply.address, reply.mask, reply.router, reply.dns)
        || reply.seconds < 4
    {
        return Err(());
    }
    if reply.renew == 0 {
        reply.renew = reply.seconds / 2;
    }
    if reply.rebind == 0 {
        reply.rebind = (u64::from(reply.seconds) * 7 / 8) as u32;
    }
    if reply.renew >= reply.rebind || reply.rebind >= reply.seconds {
        return Err(());
    }
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_configuration_without_gateway_and_small_subnets() {
        assert!(valid_static(
            [10, 0, 2, 15],
            [255, 255, 255, 0],
            [0; 4],
            [0; 4]
        ));
        assert!(valid_static(
            [10, 0, 2, 14],
            [255, 255, 255, 254],
            [10, 0, 2, 15],
            [0; 4]
        ));
        assert!(valid_static(
            [10, 0, 2, 15],
            [255, 255, 255, 255],
            [0; 4],
            [0; 4]
        ));
        for (ip, mask, gateway, dns) in [
            ([10, 0, 2, 0], [255, 255, 255, 0], [0; 4], [0; 4]),
            ([10, 0, 2, 255], [255, 255, 255, 0], [0; 4], [0; 4]),
            ([10, 0, 2, 15], [255, 0, 255, 0], [0; 4], [0; 4]),
            ([10, 0, 2, 15], [0; 4], [0; 4], [0; 4]),
            ([10, 0, 2, 15], [255, 255, 255, 0], [10, 0, 3, 2], [0; 4]),
            ([10, 0, 2, 15], [255, 255, 255, 0], [10, 0, 2, 15], [0; 4]),
            ([10, 0, 2, 15], [255, 255, 255, 0], [10, 0, 2, 255], [0; 4]),
            ([10, 0, 2, 15], [255, 255, 255, 0], [0; 4], [224, 0, 0, 1]),
        ] {
            assert!(!valid_static(ip, mask, gateway, dns));
        }
        assert!(!valid_config(
            [10, 0, 2, 15],
            [255, 255, 255, 0],
            [0; 4],
            [0; 4]
        ));
    }

    fn packet() -> Vec<u8> {
        let mut p = vec![0; 240];
        p[..3].copy_from_slice(&[2, 1, 6]);
        p[4..8].copy_from_slice(&42u32.to_be_bytes());
        p[16..20].copy_from_slice(&[10, 0, 2, 15]);
        p[28..34].copy_from_slice(&[2, 3, 4, 5, 6, 7]);
        p[236..240].copy_from_slice(&[99, 130, 83, 99]);
        p.extend_from_slice(&[
            53, 1, 5, 54, 4, 10, 0, 2, 2, 1, 4, 255, 255, 255, 0, 3, 4, 10, 0, 2, 2, 6, 4, 10, 0,
            2, 3, 51, 4, 0, 0, 0, 60, 255,
        ]);
        p
    }

    fn parse(p: &[u8]) -> Result<Reply, ()> {
        decode(p, 42, [2, 3, 4, 5, 6, 7])
    }

    #[test]
    fn lease_and_timers() {
        let r = parse(&packet()).unwrap();
        assert_eq!((r.seconds, r.renew, r.rebind), (60, 30, 52));
        assert_eq!(r.address, [10, 0, 2, 15]);
        assert_eq!(r.dns, [10, 0, 2, 3]);
    }

    #[test]
    fn malformed_truncated_duplicate_and_wrong_transaction() {
        let p = packet();
        for end in 0..p.len() {
            assert!(parse(&p[..end]).is_err(), "{end}");
        }
        for offset in [0, 1, 2, 4, 28, 236] {
            let mut bad = p.clone();
            bad[offset] ^= 1;
            assert!(parse(&bad).is_err());
        }
        for option in [
            &[53, 1, 5][..],
            &[51, 4, 0, 0, 0, 60],
            &[52, 1, 1],
            &[58, 4, 0, 0, 0, 59],
            &[6, 3, 1, 2, 3],
        ] {
            let mut bad = p[..p.len() - 1].to_vec();
            bad.extend_from_slice(option);
            bad.push(255);
            assert!(parse(&bad).is_err());
        }
    }

    #[test]
    fn explicit_nak_and_invalid_routes() {
        let mut p = packet();
        p[242] = 6;
        p[16..20].fill(0);
        assert_eq!(parse(&p).unwrap().kind, 6);
        assert!(!valid_config(
            [10, 0, 2, 0],
            [255, 255, 255, 0],
            [10, 0, 2, 2],
            [10, 0, 2, 3]
        ));
        assert!(!valid_config(
            [10, 0, 2, 15],
            [255, 0, 255, 0],
            [10, 0, 2, 2],
            [10, 0, 2, 3]
        ));
        for router in [[10, 0, 2, 0], [10, 0, 2, 255]] {
            assert!(!valid_config(
                [10, 0, 2, 15],
                [255, 255, 255, 0],
                router,
                [10, 0, 2, 3]
            ));
        }
        assert!(!valid_config(
            [10, 0, 2, 15],
            [255, 255, 255, 0],
            [10, 1, 2, 2],
            [10, 0, 2, 3]
        ));
    }
}
