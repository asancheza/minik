use core::ptr;
use minik_abi::{ArgVector, EnvVectorExt, INVALID, MAX_ARGC, MAX_ENV_EXT, PAGE_SIZE, TOO_LARGE};

use crate::{fs, memory, memory::AddressSpace};

pub const MAGIC: [u8; 4] = [0xcf, 0xfa, 0xed, 0xfe];
pub const EXIT: u64 = 0x0200_0001;

pub(crate) fn field<const N: usize>(bytes: &[u8], offset: usize) -> Result<[u8; N], i64> {
    bytes
        .get(offset..offset.checked_add(N).ok_or(INVALID)?)
        .ok_or(INVALID)?
        .try_into()
        .map_err(|_| INVALID)
}

pub(crate) fn word(bytes: &[u8], offset: usize) -> Result<u32, i64> {
    Ok(u32::from_le_bytes(field(bytes, offset)?))
}

pub(crate) fn wide(bytes: &[u8], offset: usize) -> Result<u64, i64> {
    Ok(u64::from_le_bytes(field(bytes, offset)?))
}

pub struct Image {
    pub entry: u64,
    pub main: bool,
}

pub fn recognizes(magic: [u8; 4]) -> bool {
    magic == MAGIC || magic == [0xca, 0xfe, 0xba, 0xbe]
}

pub struct File<'a> {
    source: &'a fs::Executable,
    offset: usize,
    length: usize,
}

impl<'a> File<'a> {
    async fn open(source: &'a fs::Executable) -> Result<Self, i64> {
        let length = source.len().await?;
        let mut header = [0; 8];
        source.read(0, &mut header).await?;
        if header[..4] == MAGIC {
            return Ok(Self {
                source,
                offset: 0,
                length,
            });
        }
        if header[..4] != [0xca, 0xfe, 0xba, 0xbe] {
            return Err(INVALID);
        }
        let count = u32::from_be_bytes(field(&header, 4)?) as usize;
        if count == 0 || count > 16 || 8 + count * 20 > length {
            return Err(INVALID);
        }
        let mut selected = None;
        let mut ranges = [(0usize, 0usize); 16];
        for index in 0..count {
            let mut arch = [0; 20];
            source.read(8 + index * 20, &mut arch).await?;
            let cpu = u32::from_be_bytes(field(&arch, 0)?);
            let subtype = u32::from_be_bytes(field(&arch, 4)?);
            let offset = u32::from_be_bytes(field(&arch, 8)?) as usize;
            let size = u32::from_be_bytes(field(&arch, 12)?) as usize;
            let align = u32::from_be_bytes(field(&arch, 16)?);
            let end = offset.checked_add(size).ok_or(INVALID)?;
            if align > 30
                || offset % (1usize << align) != 0
                || offset < 8 + count * 20
                || size < 32
                || end > length
                || ranges[..index].iter().any(|&(a, b)| offset < b && a < end)
            {
                return Err(INVALID);
            }
            ranges[index] = (offset, end);
            if cpu == 0x0100_0007 && subtype == 3 {
                if selected.replace((offset, size)).is_some() {
                    return Err(INVALID);
                }
            }
        }
        let (offset, length) = selected.ok_or(INVALID)?;
        Ok(Self {
            source,
            offset,
            length,
        })
    }

    pub async fn len(&self) -> Result<usize, i64> {
        Ok(self.length)
    }

    pub async fn read(&self, offset: usize, bytes: &mut [u8]) -> Result<(), i64> {
        if offset.checked_add(bytes.len()).ok_or(INVALID)? > self.length {
            return Err(INVALID);
        }
        self.source
            .read(self.offset.checked_add(offset).ok_or(INVALID)?, bytes)
            .await
    }
}

pub async fn load(space: &mut AddressSpace, source: &fs::Executable) -> Result<Image, i64> {
    let file = File::open(source).await?;
    let mut header = [0; 32];
    file.read(0, &mut header).await?;
    if word(&header, 24)? & 0x200000 != 0 {
        crate::macho_dynamic::load(space, &file).await
    } else {
        Ok(Image {
            entry: legacy_load(space, &file).await?,
            main: false,
        })
    }
}

pub fn copy(space: &AddressSpace, address: u64, bytes: &[u8]) -> Result<(), i64> {
    let mut copied = 0;
    while copied < bytes.len() {
        let destination = address.checked_add(copied as u64).ok_or(INVALID)?;
        let chunk = (PAGE_SIZE - destination as usize % PAGE_SIZE).min(bytes.len() - copied);
        unsafe {
            ptr::copy_nonoverlapping(
                bytes[copied..].as_ptr(),
                memory::direct(space.translate(destination, false)?),
                chunk,
            );
        }
        copied += chunk;
    }
    Ok(())
}

pub fn start(
    space: &mut AddressSpace,
    image: &Image,
    argv: &ArgVector,
    environment: &EnvVectorExt,
    executable: &str,
    top: u64,
) -> Result<crate::arch::Frame, i64> {
    argv.validate(MAX_ARGC)?;
    environment.validate(MAX_ENV_EXT)?;
    let mut bytes = [0; 4096];
    let mut cursor = bytes.len();
    let mut text = |value: &[u8]| -> Result<u64, i64> {
        cursor = cursor.checked_sub(value.len() + 1).ok_or(TOO_LARGE)?;
        bytes[cursor..cursor + value.len()].copy_from_slice(value);
        Ok(top - 4096 + cursor as u64)
    };
    let mut words = [0u64; 1 + MAX_ARGC + 1 + MAX_ENV_EXT + 1 + 2];
    words[0] = argv.count;
    let mut used = 1;
    for arg in argv.iter() {
        words[used] = text(arg.as_bytes())?;
        used += 1;
    }
    used += 1;
    let env_offset = used * 8;
    for entry in environment.iter() {
        words[used] = text(entry.as_bytes())?;
        used += 1;
    }
    used += 1;
    let apple_offset = used * 8;
    let mut apple_path = [0; minik_abi::MAX_PATH + 16];
    let path_len = executable.len().checked_add(16).ok_or(TOO_LARGE)?;
    if path_len > apple_path.len() {
        return Err(TOO_LARGE);
    }
    apple_path[..16].copy_from_slice(b"executable_path=");
    apple_path[16..path_len].copy_from_slice(executable.as_bytes());
    words[used] = text(&apple_path[..path_len])?;
    used += 2;
    let offset = cursor.checked_sub(used * 8).ok_or(TOO_LARGE)? & !15;
    for (index, word) in words[..used].iter().enumerate() {
        bytes[offset + index * 8..offset + index * 8 + 8].copy_from_slice(&word.to_le_bytes());
    }
    space.write(top - 4096, &bytes)?;
    let rsp = top - 4096 + offset as u64;
    Ok(crate::arch::Frame {
        rip: if image.main {
            crate::macho_runtime::ENTRY
        } else {
            image.entry
        },
        rsp,
        rdi: argv.count,
        rsi: rsp + 8,
        rdx: rsp + env_offset as u64,
        rcx: rsp + apple_offset as u64,
        r8: image.entry,
        ..crate::arch::Frame::EMPTY
    })
}

async fn legacy_load(space: &mut AddressSpace, file: &File<'_>) -> Result<u64, i64> {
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
