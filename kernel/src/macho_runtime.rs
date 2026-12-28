use minik_abi::{INVALID, PAGE_SIZE};

use crate::{macho, memory::AddressSpace};

include!(concat!(env!("OUT_DIR"), "/darwin-exports.rs"));

pub fn resolve(name: &str) -> Result<u64, i64> {
    EXPORTS
        .iter()
        .find_map(|&(symbol, address)| (symbol == name).then_some(address))
        .ok_or_else(|| {
            crate::log!("darwin: unresolved libSystem symbol {}\n", name);
            INVALID
        })
}

pub fn load(space: &mut AddressSpace) -> Result<(), i64> {
    for (base, bytes, writable, capacity) in [
        (
            0x0100_0000u64,
            &include_bytes!(concat!(env!("OUT_DIR"), "/darwin-text.bin"))[..],
            false,
            0x10000usize,
        ),
        (
            0x0101_0000,
            &include_bytes!(concat!(env!("OUT_DIR"), "/darwin-data.bin"))[..],
            true,
            4 * PAGE_SIZE,
        ),
    ] {
        if bytes.is_empty() || bytes.len() > capacity {
            return Err(INVALID);
        }
        for offset in (0..bytes.len()).step_by(PAGE_SIZE) {
            space.map(base + offset as u64, writable, !writable)?;
        }
        macho::copy(space, base, bytes)?;
    }
    Ok(())
}
