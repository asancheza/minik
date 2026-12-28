use core::{arch::asm, ptr};
use minik_abi::{INVALID, NO_MEMORY, PAGE_SIZE, QUOTA, VM_EXEC, VM_READ, VM_WRITE};

use crate::boot::MemoryMap;
mod linux;

const MAX_FRAMES: usize = 512 * 1024 * 1024 / PAGE_SIZE;
const DEFAULT_LIMIT: usize = 512;
const MAX_LIMIT: usize = 8192;
const RECORD_FRAMES: usize = 510;
const REGION_START: u64 = 0x4000_0000;
const REGION_END: u64 = 0x5000_0000;
const ADDRESS_MASK: u64 = 0x000f_ffff_ffff_f000;
pub const USER_LIMIT: u64 = 0x8000_0000;
const PRESENT: u64 = 1;
const WRITABLE: u64 = 2;
const USER: u64 = 4;
const NX: u64 = 1 << 63;
const COPY_NEW: u64 = 1 << 9;
pub const STACK_BASE: u64 = 0xffff_ffff_a000_0000;
pub const STACK_STRIDE: u64 = 0x20000;

static mut BITMAP: [u64; MAX_FRAMES / 64] = [u64::MAX; MAX_FRAMES / 64];
static mut DIRECT: u64 = 0;
static mut KERNEL_ROOT: u64 = 0;
static mut TOTAL: usize = 0;
static mut FREE: usize = 0;
static mut CURSOR: usize = 0;

pub fn init(map: &MemoryMap, direct: u64) {
    unsafe {
        DIRECT = direct;
        asm!("mov {}, cr3", out(reg) KERNEL_ROOT, options(nomem, nostack));
        KERNEL_ROOT &= ADDRESS_MASK;
        for index in 0..map.count as usize {
            let entry = &**map.entries.add(index);
            if entry.kind != 0 {
                continue;
            }

            let first = entry.base.div_ceil(PAGE_SIZE as u64) as usize;
            let end = ((entry.base + entry.length) / PAGE_SIZE as u64) as usize;
            for frame in first.max(1)..end.min(MAX_FRAMES) {
                BITMAP[frame / 64] &= !(1 << (frame % 64));
                TOTAL += 1;
                FREE += 1;
            }
        }
    }
}

pub fn stats() -> (usize, usize) {
    unsafe { (TOTAL, FREE) }
}

/// Permanent supervisor-only stacks, published before address spaces/APs.
/// Each slot has an absent page below and above its usable pages.
pub fn kernel_stack(slot: usize, pages: usize) -> u64 {
    assert!(slot < 44 && pages > 0 && pages + 2 < STACK_STRIDE as usize / PAGE_SIZE);
    let bottom = STACK_BASE + slot as u64 * STACK_STRIDE + PAGE_SIZE as u64;
    for guard in [
        bottom - PAGE_SIZE as u64,
        bottom + (pages * PAGE_SIZE) as u64,
    ] {
        unsafe {
            let mut table = KERNEL_ROOT;
            for shift in [39, 30, 21, 12] {
                let entry = *(direct(table) as *const u64).add(((guard >> shift) & 511) as usize);
                if entry & PRESENT == 0 {
                    break;
                }
                assert!(
                    shift != 12 && entry & (1 << 7) == 0,
                    "kernel guard already mapped"
                );
                table = entry & ADDRESS_MASK;
            }
        }
    }
    for page in 0..pages {
        let address = bottom + (page * PAGE_SIZE) as u64;
        unsafe {
            let mut table = KERNEL_ROOT;
            for shift in [39, 30, 21] {
                let entry = (direct(table) as *mut u64).add(((address >> shift) & 511) as usize);
                assert_eq!(*entry & (1 << 7), 0, "stack overlaps huge mapping");
                if *entry & PRESENT == 0 {
                    *entry = allocate_frame().expect("kernel stack table") | PRESENT | WRITABLE;
                }
                table = *entry & ADDRESS_MASK;
            }
            let entry = (direct(table) as *mut u64).add(((address >> 12) & 511) as usize);
            assert_eq!(*entry, 0, "kernel stack slot reused");
            *entry = allocate_frame().expect("kernel stack frame") | PRESENT | WRITABLE | NX;
        }
    }
    activate_kernel();
    bottom + (pages * PAGE_SIZE) as u64
}

pub fn stack_region(address: u64) -> Option<usize> {
    if !(STACK_BASE..STACK_BASE + 44 * STACK_STRIDE).contains(&address) {
        return None;
    }
    Some(((address - STACK_BASE) / STACK_STRIDE) as usize)
}

pub fn allocate_dma_pages(count: usize) -> Result<u64, i64> {
    if count == 0 || count > 16 {
        return Err(INVALID);
    }
    unsafe {
        for first in 1..=MAX_FRAMES - count {
            if (first..first + count).all(|frame| BITMAP[frame / 64] & (1 << (frame % 64)) == 0) {
                for frame in first..first + count {
                    BITMAP[frame / 64] |= 1 << (frame % 64);
                }
                FREE -= count;
                let address = (first * PAGE_SIZE) as u64;
                ptr::write_bytes(direct(address), 0, count * PAGE_SIZE);
                return Ok(address);
            }
        }
    }
    Err(NO_MEMORY)
}

/// # Safety
/// The caller must own this allocation and stop all device access before reuse.
pub unsafe fn release_dma_pages(address: u64, count: usize) {
    assert!(count > 0 && count <= 16 && address != 0 && address % PAGE_SIZE as u64 == 0);
    assert!(address + (count * PAGE_SIZE) as u64 <= (MAX_FRAMES * PAGE_SIZE) as u64);
    for page in 0..count {
        free_frame(address + (page * PAGE_SIZE) as u64);
    }
}

pub fn direct(physical: u64) -> *mut u8 {
    unsafe { (DIRECT + physical) as *mut u8 }
}

pub fn activate_kernel() {
    unsafe { asm!("mov cr3, {}", in(reg) KERNEL_ROOT, options(nostack)) };
}

// Bootstrap only, before publishing any address spaces or starting APs.
pub fn map_device(physical: u64) -> *mut u8 {
    unsafe {
        let address = DIRECT + physical;
        let mut table = KERNEL_ROOT;
        for shift in [39, 30, 21] {
            let entry = (direct(table) as *mut u64).add(((address >> shift) & 511) as usize);
            if *entry & PRESENT == 0 {
                *entry = allocate_frame().expect("map APIC tables") | PRESENT | WRITABLE;
            }
            assert_eq!(*entry & (1 << 7), 0, "APIC overlaps huge direct mapping");
            table = *entry & ADDRESS_MASK;
        }
        let entry = (direct(table) as *mut u64).add(((address >> 12) & 511) as usize);
        *entry = physical | PRESENT | WRITABLE | NX | 0x18;
        activate_kernel();
        direct(physical)
    }
}

/// Bootstrap only. Reuse Limine's supervisor direct mapping, with no second
/// differently cached alias and no framebuffer frames in the owned-RAM pool.
pub fn map_framebuffer(physical: u64, length: u64) -> Option<*mut u8> {
    let start = unsafe { DIRECT.checked_add(physical)? };
    start.checked_add(length.checked_add(4095)? & !4095)?;
    if start < 0xffff_8000_0000_0000 {
        return None;
    }
    // Validate the entire inherited mapping before changing any leaf.
    for update in [false, true] {
        for offset in (0..length.next_multiple_of(4096)).step_by(4096) {
            let address = start + offset;
            let mut table = unsafe { KERNEL_ROOT };
            for shift in [39, 30, 21, 12] {
                unsafe {
                    let entry =
                        (direct(table) as *mut u64).add(((address >> shift) & 511) as usize);
                    let value = *entry;
                    if value & (PRESENT | WRITABLE) != PRESENT | WRITABLE {
                        crate::log!(
                            "display: rejected mapping at shift={} entry={:#x} address={:#x}\n",
                            shift,
                            value,
                            address
                        );
                        return None;
                    }
                    let huge = shift != 12 && value & (1 << 7) != 0;
                    if huge && shift == 39 {
                        return None;
                    }
                    if huge || shift == 12 {
                        let mask = (1u64 << shift) - 1;
                        if (value & ADDRESS_MASK & !mask) | (address & mask) != physical + offset {
                            crate::log!("display: physical mismatch shift={} entry={:#x} address={:#x} expected={:#x}\n",
                                shift, value, address, physical + offset);
                            return None;
                        }
                        if update {
                            *entry = (value & !USER) | NX;
                        }
                        break;
                    }
                    table = value & ADDRESS_MASK;
                }
            }
        }
    }
    activate_kernel();
    Some(start as *mut u8)
}

fn allocate_frame() -> Result<u64, i64> {
    unsafe {
        for offset in 0..MAX_FRAMES {
            let frame = (CURSOR + offset) % MAX_FRAMES;
            let bit = 1 << (frame % 64);
            if BITMAP[frame / 64] & bit == 0 {
                BITMAP[frame / 64] |= bit;
                FREE -= 1;
                CURSOR = (frame + 1) % MAX_FRAMES;
                let address = (frame * PAGE_SIZE) as u64;
                ptr::write_bytes(direct(address), 0, PAGE_SIZE);
                return Ok(address);
            }
        }
    }
    Err(NO_MEMORY)
}

unsafe fn free_frame(address: u64) {
    let frame = address as usize / PAGE_SIZE;
    assert!(frame < MAX_FRAMES && BITMAP[frame / 64] & (1 << (frame % 64)) != 0);
    BITMAP[frame / 64] &= !(1 << (frame % 64));
    FREE += 1;
}

#[repr(C)]
struct Ownership {
    next: u64,
    used: usize,
    frames: [u64; RECORD_FRAMES],
}

const _: () = assert!(core::mem::size_of::<Ownership>() == PAGE_SIZE);

const REGION_CAPACITY: usize = 32;

#[derive(Clone, Copy)]
struct Region {
    start: u64,
    end: u64,
    protection: u64,
    file_end: u64,
    file_node: usize,
}

impl Region {
    fn backed(&self, address: u64) -> bool {
        self.file_node == 0 || (address / PAGE_SIZE as u64) < self.file_end.div_ceil(PAGE_SIZE as u64)
    }
}

const EMPTY_REGION: Region = Region {
    start: 0,
    end: 0,
    protection: 0,
    file_end: 0,
    file_node: 0,
};

pub struct AddressSpace {
    pub root: u64,
    pub group: u64,
    records: u64,
    count: usize,
    limit: usize,
    regions: [Region; REGION_CAPACITY],
    linux_image: [(u64, u64); 16],
}

impl AddressSpace {
    pub const EMPTY: Self = Self {
        root: 0,
        group: 1,
        records: 0,
        count: 0,
        limit: DEFAULT_LIMIT,
        regions: [EMPTY_REGION; REGION_CAPACITY],
        linux_image: [(0, 0); 16],
    };

    pub fn create(&mut self) -> Result<(), i64> {
        self.root = self.frame()?;
        unsafe {
            let source = direct(KERNEL_ROOT) as *const u64;
            let target = direct(self.root) as *mut u64;
            ptr::copy_nonoverlapping(source.add(256), target.add(256), 256);
        }
        Ok(())
    }

    fn charged_frame(&mut self) -> Result<u64, i64> {
        if self.count == self.limit {
            return Err(NO_MEMORY);
        }
        crate::groups::pages(self.group, true)?;
        let address = match allocate_frame() {
            Ok(address) => address,
            Err(error) => {
                crate::groups::pages(self.group, false).expect("rollback frame quota");
                return Err(error);
            }
        };
        self.count += 1;
        Ok(address)
    }

    fn frame(&mut self) -> Result<u64, i64> {
        let checkpoint = self.count;
        let needs_record = self.records == 0
            || unsafe { (*direct(self.records).cast::<Ownership>()).used == RECORD_FRAMES };
        if needs_record {
            let record = self.charged_frame()?;
            unsafe { (*direct(record).cast::<Ownership>()).next = self.records };
            self.records = record;
        }
        let address = match self.charged_frame() {
            Ok(address) => address,
            Err(error) => {
                self.rollback(checkpoint);
                return Err(error);
            }
        };
        unsafe {
            let record = &mut *direct(self.records).cast::<Ownership>();
            record.frames[record.used] = address;
            record.used += 1;
        }
        Ok(address)
    }

    fn uncharge(&mut self, physical: u64) {
        unsafe { free_frame(physical) };
        self.count -= 1;
        crate::groups::pages(self.group, false).expect("release frame quota");
    }

    fn rollback(&mut self, checkpoint: usize) {
        while self.count > checkpoint {
            let physical = self.records;
            let record = unsafe { &mut *direct(physical).cast::<Ownership>() };
            if record.used == 0 {
                self.records = record.next;
                self.uncharge(physical);
            } else {
                record.used -= 1;
                let frame = record.frames[record.used];
                self.uncharge(frame);
            }
        }
    }

    pub fn remaining(&self) -> usize {
        self.limit - self.count
    }

    pub fn limit(&self) -> usize {
        self.limit
    }

    pub fn owned(&self) -> u64 {
        self.count as u64
    }

    pub fn map(&mut self, address: u64, writable: bool, executable: bool) -> Result<u64, i64> {
        if !(PAGE_SIZE as u64..USER_LIMIT).contains(&address)
            || address % PAGE_SIZE as u64 != 0
            || writable && executable
        {
            return Err(INVALID);
        }
        crate::smp::quiesce();
        let indices = [
            (address >> 39) & 511,
            (address >> 30) & 511,
            (address >> 21) & 511,
            (address >> 12) & 511,
        ];
        let checkpoint = self.count;
        let mut linked = [ptr::null_mut::<u64>(); 3];
        let result = (|| {
            let mut table = self.root;
            for (level, &index) in indices[..3].iter().enumerate() {
                unsafe {
                    let entry = (direct(table) as *mut u64).add(index as usize);
                    if *entry & PRESENT == 0 {
                        *entry = self.frame()? | PRESENT | WRITABLE | USER;
                        linked[level] = entry;
                    }
                    table = *entry & ADDRESS_MASK;
                }
            }
            unsafe {
                let entry = (direct(table) as *mut u64).add(indices[3] as usize);
                if *entry & PRESENT != 0 {
                    return Err(INVALID);
                }
                let frame = self.frame()?;
                *entry = frame
                    | PRESENT
                    | USER
                    | if writable { WRITABLE } else { 0 }
                    | if executable { 0 } else { NX };
                Ok(frame)
            }
        })();
        if result.is_err() {
            for entry in linked.into_iter().rev().filter(|entry| !entry.is_null()) {
                unsafe { *entry = 0 };
            }
            self.rollback(checkpoint);
        }
        result
    }

    fn release(&mut self, physical: u64) {
        let mut current = self.records;
        let mut previous = 0;
        while current != 0 {
            let record = unsafe { &mut *direct(current).cast::<Ownership>() };
            if let Some(index) = record.frames[..record.used]
                .iter()
                .position(|&p| p == physical)
            {
                record.used -= 1;
                record.frames[index] = record.frames[record.used];
                let empty = record.used == 0;
                let next = record.next;
                self.uncharge(physical);
                if empty {
                    if previous == 0 {
                        self.records = next;
                    } else {
                        unsafe { (*direct(previous).cast::<Ownership>()).next = next };
                    }
                    self.uncharge(current);
                }
                return;
            }
            previous = current;
            current = record.next;
        }
        panic!("unowned user frame");
    }

    pub fn unmap(&mut self, address: u64) {
        crate::smp::quiesce();
        let mut entries = [ptr::null_mut::<u64>(); 4];
        let mut table = self.root;
        for (level, shift) in [39, 30, 21, 12].into_iter().enumerate() {
            let entry =
                unsafe { (direct(table) as *mut u64).add(((address >> shift) & 511) as usize) };
            if unsafe { *entry } & PRESENT == 0 {
                return;
            }
            entries[level] = entry;
            table = unsafe { *entry } & ADDRESS_MASK;
        }
        unsafe { *entries[3] = 0 };
        self.release(table);
        for level in (0..3).rev() {
            let physical = unsafe { *entries[level] } & ADDRESS_MASK;
            let empty = unsafe { core::slice::from_raw_parts(direct(physical).cast::<u64>(), 512) }
                .iter()
                .all(|&entry| entry == 0);
            if !empty {
                break;
            }
            unsafe { *entries[level] = 0 };
            self.release(physical);
        }
    }

    pub fn check_execute(&self, address: u64) -> Result<(), i64> {
        self.translate(address, false)?;
        let mut table = self.root;
        for shift in [39, 30, 21, 12] {
            let entry = unsafe {
                *((direct(table) as *const u64).add(((address >> shift) & 511) as usize))
            };
            if entry & NX != 0 {
                return Err(INVALID);
            }
            table = entry & ADDRESS_MASK;
        }
        Ok(())
    }

    pub fn translate(&self, address: u64, writable: bool) -> Result<u64, i64> {
        if !(PAGE_SIZE as u64..USER_LIMIT).contains(&address) {
            return Err(INVALID);
        }
        let mut table = self.root;
        for shift in [39, 30, 21, 12] {
            let entry = unsafe {
                *((direct(table) as *const u64).add(((address >> shift) & 511) as usize))
            };
            if entry & (PRESENT | USER) != PRESENT | USER
                || writable && entry & WRITABLE == 0
                || shift != 12 && entry & (1 << 7) != 0
            {
                return Err(INVALID);
            }
            table = entry & ADDRESS_MASK;
        }
        Ok(table + address % PAGE_SIZE as u64)
    }

    pub fn read(&mut self, address: u64, output: &mut [u8]) -> Result<(), i64> {
        self.prepare(address, output.len(), false)?;
        for (index, byte) in output.iter_mut().enumerate() {
            *byte = unsafe { *direct(self.translate(address + index as u64, false)?) };
        }
        Ok(())
    }

    pub fn read_pages(&mut self, address: u64, output: &mut [u8]) -> Result<(), i64> {
        self.prepare(address, output.len(), false)?;
        // The kernel gate keeps mappings stable throughout this prepared copy.
        let mut copied = 0;
        while copied < output.len() {
            let source = address + copied as u64;
            let length =
                (PAGE_SIZE - (source % PAGE_SIZE as u64) as usize).min(output.len() - copied);
            let physical = self.translate(source, false)?;
            unsafe {
                ptr::copy_nonoverlapping(direct(physical), output.as_mut_ptr().add(copied), length);
            }
            copied += length;
        }
        Ok(())
    }

    pub fn write(&mut self, address: u64, input: &[u8]) -> Result<(), i64> {
        self.prepare(address, input.len(), true)?;
        for (index, &byte) in input.iter().enumerate() {
            unsafe { *direct(self.translate(address + index as u64, true)?) = byte };
        }
        Ok(())
    }

    pub fn check_write(&mut self, address: u64, length: usize) -> Result<(), i64> {
        self.prepare(address, length, true)
    }

    fn prepare(&mut self, address: u64, length: usize, writable: bool) -> Result<(), i64> {
        self.check_range(address, length)?;
        if length != 0 {
            let end = address + length as u64;
            // Validate the entire buffer before allocating or changing user bytes.
            for page in ((address & !(PAGE_SIZE as u64 - 1))..end).step_by(PAGE_SIZE) {
                if self.translate(page, writable).is_err() {
                    let region = self.region(page).ok_or(INVALID)?;
                    if region.protection == 0
                        || !region.backed(page)
                        || writable && region.protection & VM_WRITE == 0
                    {
                        return Err(INVALID);
                    }
                }
            }
            for page in ((address & !(PAGE_SIZE as u64 - 1))..end).step_by(PAGE_SIZE) {
                if self.translate(page, writable).is_err() {
                    if let Err(error) = self.resolve(page, writable, false) {
                        for previous in
                            ((address & !(PAGE_SIZE as u64 - 1))..page).step_by(PAGE_SIZE)
                        {
                            if self.copy_mark(previous, false) {
                                self.unmap(previous);
                            }
                        }
                        return Err(error);
                    }
                    self.copy_mark(page, true);
                }
            }
            for page in ((address & !(PAGE_SIZE as u64 - 1))..end).step_by(PAGE_SIZE) {
                self.copy_mark(page, false);
            }
        }
        Ok(())
    }

    // A temporary software PTE bit tracks this synchronous copy transaction,
    // without a buffer-sized kernel stack allocation. The fair gate is held.
    fn copy_mark(&self, page: u64, mark: bool) -> bool {
        let mut table = self.root;
        for shift in [39, 30, 21] {
            let entry =
                unsafe { *((direct(table) as *const u64).add(((page >> shift) & 511) as usize)) };
            if entry & PRESENT == 0 {
                return false;
            }
            table = entry & ADDRESS_MASK;
        }
        unsafe {
            let entry = (direct(table) as *mut u64).add(((page >> 12) & 511) as usize);
            let was_marked = *entry & COPY_NEW != 0;
            if mark {
                *entry |= COPY_NEW;
            } else {
                *entry &= !COPY_NEW;
            }
            was_marked
        }
    }

    fn region(&self, address: u64) -> Option<Region> {
        self.regions
            .iter()
            .copied()
            .find(|r| r.start <= address && address < r.end)
    }

    pub fn set_limit(&mut self, pages: u64) -> Result<(), i64> {
        let reserved: u64 = self
            .regions
            .iter()
            .map(|r| (r.end - r.start) / PAGE_SIZE as u64)
            .sum();
        if pages == 0 || pages > MAX_LIMIT as u64 {
            return Err(INVALID);
        }
        if pages < self.count as u64 || pages < reserved {
            return Err(QUOTA);
        }
        self.limit = pages as usize;
        Ok(())
    }

    fn valid_protection(protection: u64) -> bool {
        matches!(protection, VM_READ)
            || protection == VM_READ | VM_WRITE
            || protection == VM_READ | VM_EXEC
    }

    pub fn reserve(&mut self, pages: u64, protection: u64) -> Result<u64, i64> {
        if pages == 0 || pages > self.limit as u64 || !Self::valid_protection(protection) {
            return Err(INVALID);
        }
        let reserved: u64 = self
            .regions
            .iter()
            .map(|r| (r.end - r.start) / PAGE_SIZE as u64)
            .sum();
        if reserved + pages > self.limit as u64 {
            return Err(QUOTA);
        }
        let slot = self
            .regions
            .iter()
            .position(|r| r.start == 0)
            .ok_or(NO_MEMORY)?;
        let length = pages * PAGE_SIZE as u64;
        let mut start = REGION_START;
        loop {
            let end = start
                .checked_add(length)
                .filter(|&end| end <= REGION_END)
                .ok_or(NO_MEMORY)?;
            if let Some(region) = self.regions.iter().find(|r| start < r.end && end > r.start) {
                start = region.end;
            } else {
                self.regions[slot] = Region {
                    start,
                    end,
                    protection,
                    file_end: 0,
                    file_node: 0,
                };
                return Ok(start);
            }
        }
    }

    pub fn resolve(&mut self, address: u64, writable: bool, execute: bool) -> Result<(), i64> {
        let region = self.region(address).ok_or(INVALID)?;
        if region.protection == 0
            || !region.backed(address)
            || writable && region.protection & VM_WRITE == 0
            || execute && region.protection & VM_EXEC == 0
        {
            return Err(INVALID);
        }
        // A peer can have filled this page while this fault waited for the gate.
        if self.translate(address, writable).is_ok() {
            return if execute {
                self.check_execute(address)
            } else {
                Ok(())
            };
        }
        self.map(
            address & !(PAGE_SIZE as u64 - 1),
            region.protection & VM_WRITE != 0,
            region.protection & VM_EXEC != 0,
        )?;
        Ok(())
    }

    pub fn remove_region(&mut self, start: u64, pages: u64) -> Result<(), i64> {
        let index = self.exact_region(start, pages)?;
        let end = self.regions[index].end;
        for page in (start..end).step_by(PAGE_SIZE) {
            self.unmap(page);
        }
        if self.regions[index].file_node != 0 {
            crate::fs::release(self.regions[index].file_node - 1);
        }
        self.regions[index] = EMPTY_REGION;
        Ok(())
    }

    fn exact_region(&self, start: u64, pages: u64) -> Result<usize, i64> {
        let length = pages.checked_mul(PAGE_SIZE as u64).ok_or(INVALID)?;
        let end = start.checked_add(length).ok_or(INVALID)?;
        self.regions
            .iter()
            .position(|r| r.start != 0 && r.start == start && r.end == end)
            .ok_or(INVALID)
    }

    pub fn protect_region(&mut self, start: u64, pages: u64, protection: u64) -> Result<(), i64> {
        if !Self::valid_protection(protection) {
            return Err(INVALID);
        }
        let index = self.exact_region(start, pages)?;
        crate::smp::quiesce();
        for page in (start..self.regions[index].end).step_by(PAGE_SIZE) {
            if self.translate(page, false).is_err() {
                continue;
            }
            let mut table = self.root;
            for shift in [39, 30, 21] {
                table = unsafe {
                    *((direct(table) as *const u64).add(((page >> shift) & 511) as usize))
                } & ADDRESS_MASK;
            }
            unsafe {
                let entry = (direct(table) as *mut u64).add(((page >> 12) & 511) as usize);
                *entry = (*entry & !(WRITABLE | NX))
                    | if protection & VM_WRITE != 0 {
                        WRITABLE
                    } else {
                        0
                    }
                    | if protection & VM_EXEC != 0 { 0 } else { NX };
            }
        }
        self.regions[index].protection = protection;
        Ok(())
    }

    fn check_range(&self, address: u64, length: usize) -> Result<(), i64> {
        if length == 0 {
            return Ok(());
        }
        if address < PAGE_SIZE as u64
            || address.checked_add(length as u64).ok_or(INVALID)? > USER_LIMIT
        {
            return Err(INVALID);
        }
        Ok(())
    }

    pub unsafe fn activate(&self) {
        asm!("mov cr3, {}", in(reg) self.root, options(nostack));
    }

    pub fn destroy(&mut self) {
        crate::smp::quiesce();
        for region in self.regions.iter().filter(|region| region.file_node != 0) {
            crate::fs::release(region.file_node - 1);
        }
        self.rollback(0);
        *self = Self::EMPTY;
    }
}
