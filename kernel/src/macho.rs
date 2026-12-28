use core::ptr;
use minik_abi::{INVALID, PAGE_SIZE};

use crate::{fs, memory, memory::AddressSpace};

pub const MAGIC: [u8; 4] = [0xcf, 0xfa, 0xed, 0xfe];
pub const WRITE: u64 = 0x0200_0004;
pub const EXIT: u64 = 0x0200_0001;

fn field<const N: usize>(bytes: &[u8], offset: usize) -> Result<[u8; N], i64> {
    bytes
        .get(offset..offset.checked_add(N).ok_or(INVALID)?)
        .ok_or(INVALID)?
        .try_into()
        .map_err(|_| INVALID)
}

fn word(bytes: &[u8], offset: usize) -> Result<u32, i64> {
    Ok(u32::from_le_bytes(field(bytes, offset)?))
}

fn wide(bytes: &[u8], offset: usize) -> Result<u64, i64> {
    Ok(u64::from_le_bytes(field(bytes, offset)?))
}

pub async fn load(space: &mut AddressSpace, file: &fs::Executable) -> Result<u64, i64> {
    let length = file.len().await?;
    let mut header = [0; 32];
    file.read(0, &mut header).await?;
    let count = word(&header, 16)? as usize;
    let end = 32usize
        .checked_add(word(&header, 20)? as usize)
        .ok_or(INVALID)?;
    if header[..4] != MAGIC
        || word(&header, 4)? != 0x0100_0007
        || word(&header, 8)? != 3
        || word(&header, 12)? != 2
        || word(&header, 24)? != 1
        || word(&header, 28)? != 0
        || count == 0
        || count > 16
        || end > length
    {
        return Err(INVALID);
    }

    let mut offset = 32usize;
    let mut entry = None;
    let mut executable_ranges = [(0, 0); 16];
    for range in executable_ranges.iter_mut().take(count) {
        let mut command = [0; 8];
        if offset.checked_add(8).ok_or(INVALID)? > end {
            return Err(INVALID);
        }
        file.read(offset, &mut command).await?;
        let size = word(&command, 4)? as usize;
        let next = offset.checked_add(size).ok_or(INVALID)?;
        if size < 8 || size % 8 != 0 || next > end {
            return Err(INVALID);
        }
        match word(&command, 0)? {
            0x19 => {
                if size < 72 {
                    return Err(INVALID);
                }
                let mut segment = [0; 72];
                file.read(offset, &mut segment).await?;
                let address = wide(&segment, 24)?;
                let memory_size = wide(&segment, 32)?;
                let file_offset = wide(&segment, 40)?;
                let file_size = wide(&segment, 48)?;
                let maximum = word(&segment, 56)?;
                let protection = word(&segment, 60)?;
                let sections = word(&segment, 64)? as usize;
                if sections.checked_mul(80).and_then(|n| n.checked_add(72)) != Some(size)
                    || word(&segment, 68)? != 0
                    || maximum & !7 != 0
                    || protection & !maximum != 0
                    || protection & 6 == 6
                    || file_size > memory_size
                    || file_offset.checked_add(file_size).ok_or(INVALID)? > length as u64
                {
                    return Err(INVALID);
                }
                if segment[8..24] == *b"__PAGEZERO\0\0\0\0\0\0"
                    && address == 0
                    && file_size == 0
                    && maximum == 0
                    && protection == 0
                    && memory_size <= 0x400000
                    && sections == 0
                {
                    offset = next;
                    continue;
                }
                if protection & 1 == 0
                    || address < 0x400000
                    || address % PAGE_SIZE as u64 != 0
                    || address.checked_add(memory_size).ok_or(INVALID)? > 0x1000000
                    || memory_size == 0
                {
                    return Err(INVALID);
                }
                let last = (address + memory_size).div_ceil(PAGE_SIZE as u64) * PAGE_SIZE as u64;
                for page in (address..last).step_by(PAGE_SIZE) {
                    space.map(page, protection & 2 != 0, protection & 4 != 0)?;
                }
                let mut copied = 0usize;
                let mut bytes = [0; PAGE_SIZE];
                while copied < file_size as usize {
                    let chunk = PAGE_SIZE.min(file_size as usize - copied);
                    file.read(file_offset as usize + copied, &mut bytes[..chunk])
                        .await?;
                    unsafe {
                        ptr::copy_nonoverlapping(
                            bytes.as_ptr(),
                            memory::direct(space.translate(address + copied as u64, false)?),
                            chunk,
                        );
                    }
                    copied += chunk;
                }
                if protection & 4 != 0 {
                    *range = (address, address + file_size);
                }
            }
            5 => {
                if size != 184 || entry.is_some() {
                    return Err(INVALID);
                }
                let mut thread = [0; 184];
                file.read(offset, &mut thread).await?;
                if word(&thread, 8)? != 4 || word(&thread, 12)? != 42 {
                    return Err(INVALID);
                }
                entry = Some(wide(&thread, 144)?);
            }
            // No dyld, dylibs, LC_MAIN, relocations or unknown command semantics.
            _ => return Err(INVALID),
        }
        offset = next;
    }
    let entry = entry.ok_or(INVALID)?;
    if offset != end
        || !executable_ranges
            .iter()
            .any(|&(start, end)| (start..end).contains(&entry))
    {
        return Err(INVALID);
    }
    Ok(entry)
}

pub fn result(frame: &mut crate::arch::Frame, value: i64) {
    if value >= 0 {
        frame.rax = value as u64;
        frame.rflags &= !1;
    } else {
        frame.rax = match value {
            minik_abi::BAD_FD => 9,
            minik_abi::INVALID => 14,
            minik_abi::PERMISSION => 13,
            minik_abi::READ_ONLY => 30,
            minik_abi::BROKEN_PIPE => 32,
            minik_abi::NO_MEMORY | minik_abi::QUOTA => 12,
            minik_abi::TOO_LARGE => 22,
            _ => 5,
        };
        frame.rflags |= 1;
    }
}
