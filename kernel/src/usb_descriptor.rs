//! Bounded standard USB descriptors; no class-specific interpretation.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Device {
    pub version: u16,
    pub vendor: u16,
    pub product: u16,
    pub class: u8,
    pub subclass: u8,
    pub protocol: u8,
    pub packet: u16,
    pub configurations: u8,
}

pub fn packet_size(byte: u8, speed: u8) -> Option<u16> {
    match (speed, byte) {
        (2, 8) => Some(8),
        (1, 8 | 16 | 32 | 64) | (3, 64) => Some(u16::from(byte)),
        (4, 9) => Some(512),
        _ => None,
    }
}

pub fn device(bytes: &[u8], speed: u8) -> Option<Device> {
    if bytes.len() != 18 || bytes[0] != 18 || bytes[1] != 1 || bytes[17] == 0 {
        return None;
    }
    Some(Device {
        version: u16::from_le_bytes([bytes[2], bytes[3]]),
        vendor: u16::from_le_bytes([bytes[8], bytes[9]]),
        product: u16::from_le_bytes([bytes[10], bytes[11]]),
        class: bytes[4],
        subclass: bytes[5],
        protocol: bytes[6],
        packet: packet_size(bytes[7], speed)?,
        configurations: bytes[17],
    })
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Configuration {
    pub value: u8,
    pub interfaces: u8,
    pub class: u8,
    pub subclass: u8,
    pub protocol: u8,
    pub endpoints: u8,
}

pub fn configuration_length(bytes: &[u8]) -> Option<usize> {
    if bytes.len() < 9 || bytes[0] != 9 || bytes[1] != 2 || bytes[4] == 0 || bytes[5] == 0 {
        return None;
    }
    let length = usize::from(u16::from_le_bytes([bytes[2], bytes[3]]));
    (9..=4096).contains(&length).then_some(length)
}

pub fn configuration(bytes: &[u8]) -> Option<Configuration> {
    if configuration_length(bytes)? != bytes.len() {
        return None;
    }
    let mut result = Configuration {
        value: bytes[5],
        interfaces: bytes[4],
        ..Configuration::default()
    };
    let mut offset = 9;
    let mut numbers = [false; 256];
    let mut interfaces = 0;
    let mut expected = 0;
    let mut endpoints = 0;
    let mut active = false;
    while offset < bytes.len() {
        let length = usize::from(*bytes.get(offset)?);
        if length < 2 || offset.checked_add(length)? > bytes.len() {
            return None;
        }
        let descriptor = &bytes[offset..offset + length];
        match descriptor[1] {
            4 => {
                if length < 9 || active && endpoints != expected {
                    return None;
                }
                let number = usize::from(descriptor[2]);
                if descriptor[3] == 0 {
                    if numbers[number] {
                        return None;
                    }
                    numbers[number] = true;
                    interfaces += 1;
                    if interfaces == 1 {
                        result.class = descriptor[5];
                        result.subclass = descriptor[6];
                        result.protocol = descriptor[7];
                        result.endpoints = descriptor[4];
                    }
                } else if !numbers[number] {
                    return None;
                }
                active = true;
                expected = descriptor[4];
                endpoints = 0;
            }
            5 => {
                if length < 7 || !active || descriptor[2] & 15 == 0 {
                    return None;
                }
                endpoints = endpoints.checked_add(1)?;
            }
            _ => {}
        }
        offset += length;
    }
    (active && endpoints == expected && interfaces == usize::from(result.interfaces))
        .then_some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hid() -> [u8; 25] {
        [
            9, 2, 25, 0, 1, 1, 0, 0x80, 50, 9, 4, 0, 0, 1, 3, 1, 2, 0, 7, 5, 0x81, 3, 8, 0, 10,
        ]
    }

    #[test]
    fn device_checks_speed_packet_size_and_complete_input() {
        let mut bytes = [18, 1, 0, 2, 0, 0, 0, 8, 0x27, 6, 1, 0, 0, 0, 1, 2, 3, 1];
        let parsed = device(&bytes, 1).unwrap();
        assert_eq!(
            (parsed.vendor, parsed.product, parsed.packet),
            (0x0627, 1, 8)
        );
        assert!(device(&bytes[..17], 1).is_none());
        assert!(device(&bytes, 3).is_none());
        bytes[7] = 9;
        assert_eq!(device(&bytes, 4).unwrap().packet, 512);
        bytes[17] = 0;
        assert!(device(&bytes, 4).is_none());
    }

    #[test]
    fn parses_actual_interface_and_endpoint_fields() {
        let parsed = configuration(&hid()).unwrap();
        assert_eq!(
            (
                parsed.interfaces,
                parsed.class,
                parsed.protocol,
                parsed.endpoints
            ),
            (1, 3, 2, 1)
        );
    }

    #[test]
    fn rejects_truncation_bad_walks_and_endpoint_mismatches() {
        let bytes = hid();
        for end in 0..bytes.len() {
            assert!(configuration(&bytes[..end]).is_none());
        }
        for (index, value) in [(2, 24), (4, 2), (5, 0), (9, 0), (9, 26), (13, 2), (20, 0)] {
            let mut bad = bytes;
            bad[index] = value;
            assert!(configuration(&bad).is_none(), "{index}");
        }
    }

    #[test]
    fn skips_bounded_class_descriptors_without_inventing_interfaces() {
        let mut bytes = hid().to_vec();
        bytes.splice(18..18, [3, 0x21, 0]);
        bytes[2] = bytes.len() as u8;
        assert_eq!(configuration(&bytes).unwrap().class, 3);
        bytes[18] = 1;
        assert!(configuration(&bytes).is_none());
    }
}
