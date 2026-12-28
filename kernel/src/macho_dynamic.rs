use core::str;
use minik_abi::{INVALID, PAGE_SIZE};

use crate::{
    macho::{self, field, wide, word, File, Image},
    macho_runtime,
    memory::AddressSpace,
};

const ORIGINAL: u64 = 0x1_0000_0000;
const BASE: u64 = 0x40_0000;
const LIMIT: u64 = 0x100_0000;

#[derive(Clone, Copy)]
struct Segment {
    address: u64,
    size: u64,
    offset: usize,
    bytes: usize,
    protection: u32,
}

impl Segment {
    const EMPTY: Self = Self {
        address: 0,
        size: 0,
        offset: 0,
        bytes: 0,
        protection: 0,
    };
}

fn unsupported(reason: &str) -> i64 {
    crate::log!("darwin: unsupported {}\n", reason);
    INVALID
}

fn address(value: u64) -> Result<u64, i64> {
    let address = value
        .checked_sub(ORIGINAL)
        .and_then(|n| n.checked_add(BASE))
        .ok_or(INVALID)?;
    if !(BASE..LIMIT).contains(&address) {
        return Err(INVALID);
    }
    Ok(address)
}

fn range(offset: usize, size: usize, length: usize) -> Result<(), i64> {
    if offset.checked_add(size).ok_or(INVALID)? > length {
        return Err(INVALID);
    }
    Ok(())
}

fn name(bytes: &[u8], offset: usize) -> Result<&str, i64> {
    let rest = bytes.get(offset..).ok_or(INVALID)?;
    let length = rest.iter().position(|&b| b == 0).ok_or(INVALID)?;
    if length == 0 || length > 255 {
        return Err(INVALID);
    }
    str::from_utf8(&rest[..length]).map_err(|_| INVALID)
}

fn linkedit(bytes: &[u8], length: usize) -> Result<(usize, usize), i64> {
    if bytes.len() != 16 {
        return Err(INVALID);
    }
    let offset = word(bytes, 8)? as usize;
    let size = word(bytes, 12)? as usize;
    range(offset, size, length)?;
    Ok((offset, size))
}

pub async fn load(space: &mut AddressSpace, file: &File<'_>) -> Result<Image, i64> {
    let length = file.len().await?;
    let mut header = [0; 32];
    file.read(0, &mut header).await?;
    let count = word(&header, 16)? as usize;
    let end = 32usize
        .checked_add(word(&header, 20)? as usize)
        .ok_or(INVALID)?;
    if header[..4] != macho::MAGIC
        || word(&header, 4)? != 0x01000007
        || word(&header, 8)? != 3
        || word(&header, 12)? != 2
        || word(&header, 24)? != 0x200085
        || word(&header, 28)? != 0
        || count == 0
        || count > 64
        || end > length
    {
        return Err(unsupported("Mach-O executable flags or architecture"));
    }
    let mut segments = [Segment::EMPTY; 16];
    let mut segment_count = 0;
    let mut cursor = 32;
    let mut main = None;
    let mut fixups = None;
    let mut dylinker = false;
    let mut libraries = 0;
    for _ in 0..count {
        let mut bytes = [0; 2048];
        range(cursor, 8, end)?;
        file.read(cursor, &mut bytes[..8]).await?;
        let command = word(&bytes, 0)?;
        let size = word(&bytes, 4)? as usize;
        if size < 8 || size % 8 != 0 || size > bytes.len() {
            return Err(INVALID);
        }
        range(cursor, size, end)?;
        file.read(cursor, &mut bytes[..size]).await?;
        let bytes = &bytes[..size];
        match command {
            0x19 => {
                if size < 72 || segment_count == segments.len() {
                    return Err(INVALID);
                }
                let original = wide(bytes, 24)?;
                let memory_size = wide(bytes, 32)?;
                let file_offset = usize::try_from(wide(bytes, 40)?).map_err(|_| INVALID)?;
                let file_size = usize::try_from(wide(bytes, 48)?).map_err(|_| INVALID)?;
                let maximum = word(bytes, 56)?;
                let protection = word(bytes, 60)?;
                let sections = word(bytes, 64)? as usize;
                if sections.checked_mul(80).and_then(|n| n.checked_add(72)) != Some(size)
                    || maximum & !7 != 0
                    || protection & !maximum != 0
                    || protection & 6 == 6
                    || word(bytes, 68)? & !0x10 != 0
                    || file_size as u64 > memory_size
                {
                    return Err(INVALID);
                }
                range(file_offset, file_size, length)?;
                if bytes[8..24] == *b"__PAGEZERO\0\0\0\0\0\0"
                    && original == 0
                    && memory_size == ORIGINAL
                    && maximum == 0
                    && protection == 0
                    && file_offset == 0
                    && file_size == 0
                    && sections == 0
                    && segment_count == 0
                {
                    segment_count += 1;
                    cursor += size;
                    continue;
                }
                let mapped = address(original)?;
                if mapped % PAGE_SIZE as u64 != 0
                    || memory_size == 0
                    || mapped.checked_add(memory_size).ok_or(INVALID)? > LIMIT
                    || protection & 1 == 0
                    || mapped == BASE && (file_offset != 0 || file_size < end)
                {
                    return Err(INVALID);
                }
                for index in 0..sections {
                    let section = &bytes[72 + index * 80..72 + (index + 1) * 80];
                    let section_address = wide(section, 32)?;
                    let section_size = wide(section, 40)?;
                    let kind = word(section, 64)? & 255;
                    if ![0, 1, 2, 6, 8, 11].contains(&kind) {
                        return Err(unsupported(
                            "Mach-O section semantics (initializers/TLS/lazy data)",
                        ));
                    }
                    if section_address < original
                        || section_address.checked_add(section_size).ok_or(INVALID)?
                            > original.checked_add(memory_size).ok_or(INVALID)?
                        || word(section, 60)? != 0
                    {
                        return Err(INVALID);
                    }
                    if kind != 1 {
                        let offset = word(section, 48)? as usize;
                        if offset < file_offset
                            || offset.checked_add(section_size as usize).ok_or(INVALID)?
                                > file_offset + file_size
                        {
                            return Err(INVALID);
                        }
                    }
                }
                let last = (mapped + memory_size).div_ceil(PAGE_SIZE as u64) * PAGE_SIZE as u64;
                for page in (mapped..last).step_by(PAGE_SIZE) {
                    space.map(page, protection & 2 != 0, protection & 4 != 0)?;
                }
                let mut copied = 0;
                let mut buffer = [0; PAGE_SIZE];
                while copied < file_size {
                    let chunk = PAGE_SIZE.min(file_size - copied);
                    file.read(file_offset + copied, &mut buffer[..chunk])
                        .await?;
                    macho::copy(space, mapped + copied as u64, &buffer[..chunk])?;
                    copied += chunk;
                }
                segments[segment_count] = Segment {
                    address: mapped,
                    size: memory_size,
                    offset: file_offset,
                    bytes: file_size,
                    protection,
                };
                segment_count += 1;
            }
            0x80000028 => {
                if size != 24 || main.replace(wide(bytes, 8)?).is_some() || wide(bytes, 16)? != 0 {
                    return Err(INVALID);
                }
            }
            0xe => {
                let offset = word(bytes, 8)? as usize;
                if size < 16 || offset < 12 || dylinker {
                    return Err(INVALID);
                }
                if name(bytes, offset)? != "/usr/lib/dyld" {
                    return Err(unsupported("dynamic linker"));
                }
                dylinker = true;
            }
            0xc => {
                let offset = word(bytes, 8)? as usize;
                if size < 24 || offset < 24 {
                    return Err(INVALID);
                }
                let library = name(bytes, offset)?;
                if library != "/usr/lib/libSystem.B.dylib" {
                    crate::log!("darwin: unsupported library {}\n", library);
                    return Err(INVALID);
                }
                libraries += 1;
                if libraries != 1 {
                    return Err(INVALID);
                }
            }
            0x80000034 => {
                if fixups.replace(linkedit(bytes, length)?).is_some() {
                    return Err(INVALID);
                }
            }
            0x80000033 | 0x1d | 0x26 | 0x29 => {
                linkedit(bytes, length)?;
            }
            2 => {
                if size != 24 {
                    return Err(INVALID);
                }
                range(
                    word(bytes, 8)? as usize,
                    (word(bytes, 12)? as usize).checked_mul(16).ok_or(INVALID)?,
                    length,
                )?;
                range(word(bytes, 16)? as usize, word(bytes, 20)? as usize, length)?;
            }
            0xb => {
                if size != 80
                    || word(bytes, 68)? != 0
                    || word(bytes, 76)? != 0
                    || word(bytes, 36)? != 0
                    || word(bytes, 44)? != 0
                    || word(bytes, 52)? != 0
                {
                    return Err(unsupported("dynamic relocations or legacy symbol tables"));
                }
                range(
                    word(bytes, 56)? as usize,
                    (word(bytes, 60)? as usize).checked_mul(4).ok_or(INVALID)?,
                    length,
                )?;
            }
            0x1b if size == 24 => {}
            0x2a if size == 16 => {}
            0x32 if size >= 24 => {
                if word(bytes, 8)? != 1
                    || (word(bytes, 20)? as usize)
                        .checked_mul(8)
                        .and_then(|n| n.checked_add(24))
                        != Some(size)
                {
                    return Err(unsupported("non-macOS build platform"));
                }
            }
            _ => {
                crate::log!("darwin: unsupported load command {:#x}\n", command);
                return Err(INVALID);
            }
        }
        cursor += size;
    }
    if cursor != end
        || !dylinker
        || libraries != 1
        || !segments[..segment_count].iter().any(|s| s.address == BASE)
    {
        return Err(INVALID);
    }
    let main = usize::try_from(main.ok_or(INVALID)?).map_err(|_| INVALID)?;
    let entry = segments[..segment_count]
        .iter()
        .find_map(|s| {
            (s.protection & 4 != 0 && (s.offset..s.offset + s.bytes).contains(&main))
                .then(|| s.address + (main - s.offset) as u64)
        })
        .ok_or(INVALID)?;
    let (offset, size) = fixups.ok_or_else(|| unsupported("non-chained dynamic linking"))?;
    if size < 28 || size > 4096 {
        return Err(INVALID);
    }
    let mut bytes = [0; 4096];
    file.read(offset, &mut bytes[..size]).await?;
    apply_fixups(space, &segments[..segment_count], &bytes[..size])?;
    macho_runtime::load(space)?;
    Ok(Image { entry, main: true })
}

fn apply_fixups(space: &mut AddressSpace, segments: &[Segment], bytes: &[u8]) -> Result<(), i64> {
    let starts = word(bytes, 4)? as usize;
    let imports = word(bytes, 8)? as usize;
    let symbols = word(bytes, 12)? as usize;
    let count = word(bytes, 16)? as usize;
    if word(bytes, 0)? != 0
        || word(bytes, 20)? != 1
        || word(bytes, 24)? != 0
        || count > 64
        || starts < 28
        || starts > imports
        || imports.checked_add(count * 4).ok_or(INVALID)? > symbols
        || symbols > bytes.len()
        || word(bytes, starts)? as usize != segments.len()
        || starts.checked_add(4 + segments.len() * 4).ok_or(INVALID)? > imports
    {
        return Err(unsupported("chained fixups header"));
    }
    let mut bindings = [0u64; 64];
    for (index, binding) in bindings.iter_mut().enumerate().take(count) {
        let import = word(bytes, imports + index * 4)?;
        if import & 255 != 1 {
            return Err(unsupported("non-libSystem import ordinal"));
        }
        *binding = macho_runtime::resolve(name(
            bytes,
            symbols.checked_add((import >> 9) as usize).ok_or(INVALID)?,
        )?)?;
    }
    let table_end = starts + 4 + segments.len() * 4;
    let mut record_end = table_end;
    for (index, segment) in segments.iter().enumerate() {
        let relative = word(bytes, starts + 4 + index * 4)? as usize;
        if relative == 0 {
            continue;
        }
        let offset = starts.checked_add(relative).ok_or(INVALID)?;
        if offset < record_end {
            return Err(INVALID);
        }
        range(offset, 22, imports)?;
        let size = word(bytes, offset)? as usize;
        let page_size = u16::from_le_bytes(field(bytes, offset + 4)?) as usize;
        let format = u16::from_le_bytes(field(bytes, offset + 6)?);
        let page_count = u16::from_le_bytes(field(bytes, offset + 20)?) as usize;
        range(offset, size, imports)?;
        if size < 22 + page_count * 2
            || page_size != PAGE_SIZE
            || ![2, 6].contains(&format)
            || segment.address < BASE
            || segment.protection & 2 == 0
            || wide(bytes, offset + 8)? != segment.address - BASE
            || word(bytes, offset + 16)? != 0
            || page_count as u64 != segment.size.div_ceil(PAGE_SIZE as u64)
        {
            return Err(unsupported("chained segment format"));
        }
        record_end = offset + size;
        for page in 0..page_count {
            let start = u16::from_le_bytes(field(bytes, offset + 22 + page * 2)?);
            if start == 0xffff {
                continue;
            }
            if start & 0x8000 != 0 {
                return Err(unsupported("multiple chained starts per page"));
            }
            let mut cursor = start as usize;
            loop {
                if cursor % 4 != 0
                    || cursor + 8 > PAGE_SIZE
                    || page * PAGE_SIZE + cursor + 8 > segment.bytes
                {
                    return Err(INVALID);
                }
                let location = segment.address + (page * PAGE_SIZE + cursor) as u64;
                let mut value = [0; 8];
                space.read(location, &mut value)?;
                let raw = u64::from_le_bytes(value);
                let next = ((raw >> 51) & 4095) as usize * 4;
                let value = if raw >> 63 != 0 {
                    let ordinal = (raw & 0xff_ffff) as usize;
                    if (raw >> 24) & 0x7ff_ffff != 0 || ordinal >= count {
                        return Err(unsupported("bind addend or reserved bits"));
                    }
                    bindings[ordinal]
                } else {
                    if (raw >> 36) & 0x7fff != 0 {
                        return Err(unsupported("tagged rebase or reserved bits"));
                    }
                    let target = raw & 0xf_ffff_ffff;
                    let relocated = if format == 6 {
                        BASE.checked_add(target).ok_or(INVALID)?
                    } else {
                        address(target)?
                    };
                    if !(BASE..LIMIT).contains(&relocated) {
                        return Err(INVALID);
                    }
                    space.translate(relocated, false)?;
                    relocated
                };
                space.write(location, &value.to_le_bytes())?;
                if next == 0 {
                    break;
                }
                if next < 8 {
                    return Err(INVALID);
                }
                cursor = cursor.checked_add(next).ok_or(INVALID)?;
            }
        }
    }
    Ok(())
}
