use minik_abi::{INVALID, NO_MEMORY, PAGE_SIZE, TOO_LARGE};

const CAPACITY: usize = 16;
const STACK_TOP: u64 = 0x7000_0000;
const STACK_PAGES: u64 = 16;
const HEAP_START: u64 = 0x1000_0000;

#[derive(Clone, Copy)]
pub struct Profile {
    pub pages: usize,
    pub file_bytes: usize,
    pub heap_pages: u64,
}

impl Profile {
    pub const LIGHT: Self = Self {
        pages: 512,
        file_bytes: usize::MAX,
        heap_pages: 0,
    };
    pub const LARGE: Self = Self {
        pages: 2048,
        file_bytes: 4 * 1024 * 1024,
        heap_pages: 64,
    };
    pub const PRIVATE: Self = Self {
        pages: 4096,
        file_bytes: 10 * 1024 * 1024,
        heap_pages: 64,
    };
}

#[derive(Clone, Copy)]
pub struct Segment {
    pub offset: u64,
    pub address: u64,
    pub file_bytes: u64,
    pub memory_bytes: u64,
    pub flags: u32,
}

const EMPTY: Segment = Segment {
    offset: 0,
    address: 0,
    file_bytes: 0,
    memory_bytes: 0,
    flags: 0,
};

pub struct Plan {
    pub entry: u64,
    pub offset: usize,
    pub headers: usize,
    pub segments: [Segment; CAPACITY],
    pub count: usize,
}

fn field<const N: usize>(data: &[u8], offset: usize) -> Result<[u8; N], i64> {
    data.get(offset..offset.checked_add(N).ok_or(INVALID)?)
        .ok_or(INVALID)?
        .try_into()
        .map_err(|_| INVALID)
}

impl Plan {
    pub fn new(header: &[u8], length: usize, profile: Profile) -> Result<Self, i64> {
        if length > profile.file_bytes {
            return Err(TOO_LARGE);
        }

        if header.get(..7) != Some(b"\x7fELF\x02\x01\x01")
            || u16::from_le_bytes(field(header, 16)?) != 2
            || u16::from_le_bytes(field(header, 18)?) != 62
            || u32::from_le_bytes(field(header, 20)?) != 1
            || u16::from_le_bytes(field(header, 52)?) != 64
            || u16::from_le_bytes(field(header, 54)?) != 56
        {
            return Err(INVALID);
        }
        let entry = u64::from_le_bytes(field(header, 24)?);
        let offset =
            usize::try_from(u64::from_le_bytes(field(header, 32)?)).map_err(|_| INVALID)?;
        let headers = u16::from_le_bytes(field(header, 56)?) as usize;
        if headers == 0
            || headers > CAPACITY
            || offset.checked_add(headers * 56).ok_or(INVALID)? > length
        {
            return Err(INVALID);
        }
        Ok(Self {
            entry,
            offset,
            headers,
            segments: [EMPTY; CAPACITY],
            count: 0,
        })
    }

    pub fn push(&mut self, header: &[u8], length: usize) -> Result<(), i64> {
        let kind = u32::from_le_bytes(field(header, 0)?);
        if matches!(kind, 2 | 3) {
            return Err(INVALID);
        }
        if kind != 1 {
            return Ok(());
        }
        let segment = Segment {
            flags: u32::from_le_bytes(field(header, 4)?),
            offset: u64::from_le_bytes(field(header, 8)?),
            address: u64::from_le_bytes(field(header, 16)?),
            file_bytes: u64::from_le_bytes(field(header, 32)?),
            memory_bytes: u64::from_le_bytes(field(header, 40)?),
        };
        let alignment = u64::from_le_bytes(field(header, 48)?);
        let end = segment
            .address
            .checked_add(segment.memory_bytes)
            .ok_or(INVALID)?;
        if segment.file_bytes > segment.memory_bytes
            || segment.flags & !7 != 0
            || segment.flags & 3 == 3
            || alignment > 1
                && (!alignment.is_power_of_two()
                    || segment.address % alignment != segment.offset % alignment)
            || segment.address < 0x400000
            || end > 0x1000000
            || segment
                .offset
                .checked_add(segment.file_bytes)
                .ok_or(INVALID)?
                > length as u64
        {
            return Err(INVALID);
        }
        if segment.memory_bytes == 0 {
            return Ok(());
        }
        let first = segment.address & !(PAGE_SIZE as u64 - 1);
        let last = end.div_ceil(PAGE_SIZE as u64) * PAGE_SIZE as u64;
        for other in &self.segments[..self.count] {
            let other_first = other.address & !(PAGE_SIZE as u64 - 1);
            let other_last =
                (other.address + other.memory_bytes).div_ceil(PAGE_SIZE as u64) * PAGE_SIZE as u64;
            if first < other_last && last > other_first {
                return Err(INVALID);
            }
        }
        if self.count == CAPACITY {
            return Err(INVALID);
        }
        self.segments[self.count] = segment;
        self.count += 1;
        Ok(())
    }

    pub fn required_pages(&mut self, heap_pages: u64) -> Result<usize, i64> {
        if !self.segments[..self.count].iter().any(|segment| {
            segment.flags & 1 != 0
                && (segment.address..segment.address + segment.memory_bytes).contains(&self.entry)
        }) {
            return Err(INVALID);
        }
        self.segments[..self.count].sort_unstable_by_key(|segment| segment.address);
        let mut pages = 1usize; // Root table, before dynamic ownership record pages.
        let mut previous = [u64::MAX; 3];
        let ranges = self.segments[..self.count]
            .iter()
            .map(|segment| {
                (
                    segment.address & !(PAGE_SIZE as u64 - 1),
                    (segment.address + segment.memory_bytes).div_ceil(PAGE_SIZE as u64)
                        * PAGE_SIZE as u64,
                )
            })
            .chain(core::iter::once((
                HEAP_START,
                HEAP_START + heap_pages * PAGE_SIZE as u64,
            )))
            .chain(core::iter::once((
                STACK_TOP - STACK_PAGES * PAGE_SIZE as u64,
                STACK_TOP,
            )));
        for (start, end) in ranges {
            for address in (start..end).step_by(PAGE_SIZE) {
                pages += 1;
                for (index, shift) in [39, 30, 21].into_iter().enumerate() {
                    let key = address >> shift;
                    if previous[index] != key {
                        pages += 1;
                        previous[index] = key;
                    }
                }
            }
        }
        Ok(pages + pages.div_ceil(510))
    }

    pub fn validate_budget(&mut self, profile: Profile) -> Result<usize, i64> {
        let pages = self.required_pages(profile.heap_pages)?;
        if pages > profile.pages {
            return Err(NO_MEMORY);
        }
        Ok(pages)
    }
}

#[cfg(test)]
#[path = "elf_tests.rs"]
mod tests;
