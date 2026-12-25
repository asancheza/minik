use core::{arch::asm, ptr};
use minik_abi::{INVALID, NO_MEMORY, PAGE_SIZE};

use crate::boot::MemoryMap;

const MAX_FRAMES: usize = 512 * 1024 * 1024 / PAGE_SIZE;
const MAX_OWNED: usize = 512;
const ADDRESS_MASK: u64 = 0x000f_ffff_ffff_f000;
pub const USER_LIMIT: u64 = 0x8000_0000;
const PRESENT: u64 = 1;
const WRITABLE: u64 = 2;
const USER: u64 = 4;
const NX: u64 = 1 << 63;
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

pub struct AddressSpace {
    pub root: u64,
    pub group: u64,
    frames: [u64; MAX_OWNED],
    count: usize,
}

impl AddressSpace {
    pub const EMPTY: Self = Self {
        root: 0,
        group: 1,
        frames: [0; MAX_OWNED],
        count: 0,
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

    fn frame(&mut self) -> Result<u64, i64> {
        if self.count == MAX_OWNED {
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
        self.frames[self.count] = address;
        self.count += 1;
        Ok(address)
    }

    pub fn remaining(&self) -> usize {
        MAX_OWNED - self.count
    }

    pub fn owned(&self) -> u64 {
        self.count as u64
    }

    pub fn map(&mut self, address: u64, writable: bool, executable: bool) -> Result<u64, i64> {
        if !(PAGE_SIZE as u64..USER_LIMIT).contains(&address) || address % PAGE_SIZE as u64 != 0 {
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
            while self.count > checkpoint {
                self.count -= 1;
                unsafe { free_frame(self.frames[self.count]) };
                crate::groups::pages(self.group, false).expect("rollback mapped quota");
            }
        }
        result
    }

    fn release(&mut self, physical: u64) {
        let index = self.frames[..self.count]
            .iter()
            .position(|&p| p == physical)
            .expect("owned user frame");
        self.count -= 1;
        self.frames[index] = self.frames[self.count];
        unsafe { free_frame(physical) };
        crate::groups::pages(self.group, false).expect("release mapped quota");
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

    pub fn read(&self, address: u64, output: &mut [u8]) -> Result<(), i64> {
        self.check_range(address, output.len())?;
        for (index, byte) in output.iter_mut().enumerate() {
            *byte = unsafe { *direct(self.translate(address + index as u64, false)?) };
        }
        Ok(())
    }

    pub fn write(&self, address: u64, input: &[u8]) -> Result<(), i64> {
        self.check_range(address, input.len())?;
        for (index, &byte) in input.iter().enumerate() {
            unsafe { *direct(self.translate(address + index as u64, true)?) = byte };
        }
        Ok(())
    }

    pub fn check_write(&self, address: u64, length: usize) -> Result<(), i64> {
        self.check_range(address, length)?;
        if length != 0 {
            let end = address + length as u64;
            for page in ((address & !(PAGE_SIZE as u64 - 1))..end).step_by(PAGE_SIZE) {
                self.translate(page, true)?;
            }
        }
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
        for &frame in &self.frames[..self.count] {
            unsafe { free_frame(frame) };
            crate::groups::pages(self.group, false).expect("release address space quota");
        }
        *self = Self::EMPTY;
    }
}
