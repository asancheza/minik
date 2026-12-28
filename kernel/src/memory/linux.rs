//! Linux VMA operations reuse native ownership, quotas, PTEs and demand faults.
//! The 32-slot table and default 512-page budget include no larger Linux profile.
//! File bytes are staged in a separately charged, RAII-owned address space;
//! replacement is published only after metadata and target allocations succeed.
use super::*;

pub struct FileMap {
    pub address: u64,
    end: u64,
    backed: u64,
    protection: u64,
    regions: [Region; REGION_CAPACITY],
}

pub struct Staging(pub AddressSpace);
impl Drop for Staging {
    fn drop(&mut self) {
        self.0.destroy();
    }
}

impl AddressSpace {
    pub fn linux_image_segment(&mut self, start: u64, length: u64) -> Result<(), i64> {
        let end = start.checked_add(length).ok_or(INVALID)?;
        if length == 0
            || start % PAGE_SIZE as u64 != 0
            || length % PAGE_SIZE as u64 != 0
            || start < 0x400000
            || end > 0x1000000
            || self
                .linux_image
                .iter()
                .any(|&(first, last)| first < end && start < last)
        {
            return Err(INVALID);
        }
        for page in (start..end).step_by(PAGE_SIZE) {
            self.translate(page, false)?;
        }
        let slot = self
            .linux_image
            .iter_mut()
            .find(|range| range.0 == 0)
            .ok_or(NO_MEMORY)?;
        *slot = (start, end);
        Ok(())
    }

    fn linux_image_leaf(&self, page: u64) -> Result<*mut u64, i64> {
        let mut table = self.root;
        for shift in [39, 30, 21, 12] {
            let entry = unsafe {
                direct(table)
                    .cast::<u64>()
                    .add(((page >> shift) & 511) as usize)
            };
            let value = unsafe { *entry };
            if value & PRESENT == 0 || shift != 12 && value & (1 << 7) != 0 {
                return Err(NO_MEMORY);
            }
            if shift == 12 {
                return Ok(entry);
            }
            table = value & ADDRESS_MASK;
        }
        unreachable!()
    }

    fn linux_protect_image(&mut self, start: u64, end: u64, protection: u64) -> Result<(), i64> {
        // Only the explicit Linux loader registers eager PT_LOAD ownership.
        // Preflight every page, including PROT_NONE leaves, before any mutation.
        for page in (start..end).step_by(PAGE_SIZE) {
            if !self
                .linux_image
                .iter()
                .any(|&(first, last)| first <= page && page < last)
            {
                return Err(NO_MEMORY);
            }
            self.linux_image_leaf(page)?;
        }
        crate::smp::quiesce();
        for page in (start..end).step_by(PAGE_SIZE) {
            let leaf = self
                .linux_image_leaf(page)
                .expect("preflighted Linux image");
            unsafe {
                *leaf = (*leaf & !(USER | WRITABLE | NX))
                    | if protection == 0 { 0 } else { USER }
                    | if protection & VM_WRITE != 0 {
                        WRITABLE
                    } else {
                        0
                    }
                    | if protection & VM_EXEC != 0 { 0 } else { NX };
            }
        }
        Ok(())
    }

    fn linux_range(start: u64, length: u64) -> Result<u64, i64> {
        let end = start.checked_add(length).ok_or(INVALID)?;
        if length == 0
            || start % PAGE_SIZE as u64 != 0
            || length % PAGE_SIZE as u64 != 0
            || !((0x10000000..=0x11000000).contains(&start) && end <= 0x11000000
                || (REGION_START..REGION_END).contains(&start) && end <= REGION_END)
        {
            return Err(INVALID);
        }
        Ok(end)
    }

    fn linux_regions(
        &self,
        start: u64,
        end: u64,
        add: Option<Region>,
    ) -> Result<[Region; REGION_CAPACITY], i64> {
        let mut candidates = [EMPTY_REGION; REGION_CAPACITY + 3];
        let mut count = 0;
        let mut push = |region: Region| -> Result<(), i64> {
            if region.start == region.end {
                return Ok(());
            }
            let slot = candidates.get_mut(count).ok_or(NO_MEMORY)?;
            *slot = region;
            count += 1;
            Ok(())
        };
        for region in self.regions.iter().copied().filter(|r| r.start != 0) {
            if region.end <= start || region.start >= end {
                push(region)?;
            } else {
                if region.start < start {
                    push(Region {
                        end: start,
                        ..region
                    })?;
                }
                if region.end > end {
                    push(Region {
                        start: end,
                        ..region
                    })?;
                }
            }
        }
        if let Some(region) = add {
            push(region)?;
        }
        candidates[..count].sort_unstable_by_key(|region| region.start);
        let mut next = [EMPTY_REGION; REGION_CAPACITY];
        let mut used = 0usize;
        for region in candidates[..count].iter().copied() {
            if used != 0
                && (region.file_node != 0 || (0x10000000..0x11000000).contains(&region.start))
                && next[used - 1].end == region.start
                && next[used - 1].file_node == region.file_node
                && next[used - 1].file_end == region.file_end
                && next[used - 1].protection == region.protection
            {
                next[used - 1].end = region.end;
            } else {
                let slot = next.get_mut(used).ok_or_else(|| {
                    crate::log!(
                        "minik: Linux VMA capacity live={} required={} limit={} start={:#x} end={:#x}\n",
                        self.regions.iter().filter(|r| r.start != 0).count(),
                        used + 1,
                        REGION_CAPACITY,
                        start,
                        end
                    );
                    NO_MEMORY
                })?;
                *slot = region;
                used += 1;
            }
        }
        let reserved: u64 = next
            .iter()
            .map(|r| (r.end - r.start) / PAGE_SIZE as u64)
            .sum();
        if reserved > self.limit as u64 {
            return Err(NO_MEMORY);
        }
        Ok(next)
    }

    pub fn linux_map_at(
        &mut self,
        start: u64,
        length: u64,
        protection: u64,
        replace: bool,
    ) -> Result<u64, i64> {
        let end = Self::linux_range(start, length)?;
        if protection != 0 && !Self::valid_protection(protection) {
            return Err(INVALID);
        }
        if !replace
            && self
                .regions
                .iter()
                .any(|r| r.start != 0 && r.start < end && r.end > start)
        {
            return Err(NO_MEMORY);
        }
        let next = self.linux_regions(
            start,
            end,
            Some(Region {
                start,
                end,
                protection,
                file_end: 0,
                file_node: 0,
            }),
        )?;
        // All fallible metadata work precedes destructive MAP_FIXED replacement.
        self.linux_unmap_pages(start, end);
        self.linux_install(next);
        Ok(start)
    }

    pub fn linux_map(&mut self, length: u64, protection: u64) -> Result<u64, i64> {
        if length == 0 || length % PAGE_SIZE as u64 != 0 {
            return Err(INVALID);
        }
        let pages = length / PAGE_SIZE as u64;
        if pages > self.limit as u64 {
            return Err(NO_MEMORY);
        }
        let address = self
            .reserve(pages, if protection == 0 { VM_READ } else { protection })
            .map_err(|error| if error == QUOTA { NO_MEMORY } else { error })?;
        // No user mapping is published between reserve and the PROT_NONE metadata update.
        let index = self
            .exact_region(address, pages)
            .expect("new Linux reservation");
        self.regions[index].protection = protection;
        self.linux_log_regions();
        Ok(address)
    }

    fn linux_unmap_pages(&mut self, start: u64, end: u64) {
        let old = self.regions;
        for region in old
            .iter()
            .filter(|r| r.start != 0 && r.start < end && r.end > start)
        {
            for page in (region.start.max(start)..region.end.min(end)).step_by(PAGE_SIZE) {
                self.unmap(page);
            }
        }
    }

    pub fn linux_unmap(&mut self, start: u64, length: u64) -> Result<(), i64> {
        let end = Self::linux_range(start, length)?;
        let next = self.linux_regions(start, end, None)?;
        self.linux_unmap_pages(start, end);
        self.linux_install(next);
        Ok(())
    }

    pub fn linux_protect(&mut self, start: u64, length: u64, protection: u64) -> Result<(), i64> {
        let end = start.checked_add(length).ok_or(INVALID)?;
        if length == 0 || start % PAGE_SIZE as u64 != 0 || length % PAGE_SIZE as u64 != 0 {
            return Err(INVALID);
        }
        if protection != 0 && !Self::valid_protection(protection) {
            return Err(INVALID);
        }
        if (0x400000..0x1000000).contains(&start) && end <= 0x1000000 {
            return self.linux_protect_image(start, end, protection);
        }
        Self::linux_range(start, length)?;
        let mut cursor = start;
        while cursor < end {
            let region = self.region(cursor).ok_or(NO_MEMORY)?;
            cursor = region.end.min(end);
        }
        let mut next = self.linux_regions(start, end, None)?;
        for region in self
            .regions
            .iter()
            .copied()
            .filter(|r| r.start != 0 && r.start < end && r.end > start)
        {
            let slot = next.iter_mut().find(|r| r.start == 0).ok_or(NO_MEMORY)?;
            *slot = Region {
                start: region.start.max(start),
                end: region.end.min(end),
                protection,
                ..region
            };
        }
        crate::smp::quiesce();
        for page in (start..end).step_by(PAGE_SIZE) {
            let mut table = self.root;
            let mut leaf = ptr::null_mut();
            for shift in [39, 30, 21, 12] {
                let entry = unsafe {
                    direct(table)
                        .cast::<u64>()
                        .add(((page >> shift) & 511) as usize)
                };
                if unsafe { *entry } & PRESENT == 0 {
                    break;
                }
                if shift == 12 {
                    leaf = entry;
                    break;
                }
                table = unsafe { *entry } & ADDRESS_MASK;
            }
            if !leaf.is_null() {
                unsafe {
                    *leaf = (*leaf & !(USER | WRITABLE | NX))
                        | if protection == 0 { 0 } else { USER }
                        | if protection & VM_WRITE != 0 {
                            WRITABLE
                        } else {
                            0
                        }
                        | if protection & VM_EXEC != 0 { 0 } else { NX };
                }
            }
        }
        self.linux_install(next);
        Ok(())
    }

    fn linux_install(&mut self, next: [Region; REGION_CAPACITY]) {
        for region in next.iter().filter(|r| r.file_node != 0) {
            crate::fs::retain(region.file_node - 1);
        }
        for region in self.regions.iter().filter(|r| r.file_node != 0) {
            crate::fs::release(region.file_node - 1);
        }
        self.regions = next;
        self.linux_log_regions();
    }
    fn linux_log_regions(&self) {
        crate::log!(
            "minik: Linux VMA live={} limit={}\n",
            self.regions
                .iter()
                .filter(|region| region.start != 0)
                .count(),
            REGION_CAPACITY
        );
    }

    pub fn linux_file_plan(
        &self,
        hint: u64,
        length: u64,
        protection: u64,
        fixed: bool,
        node: usize,
        available: u64,
    ) -> Result<FileMap, i64> {
        if protection != 0 && !Self::valid_protection(protection) {
            return Err(INVALID);
        }
        let mut address = if fixed { hint } else { REGION_START };
        if !fixed {
            loop {
                let end = address
                    .checked_add(length)
                    .filter(|&e| e <= REGION_END)
                    .ok_or(NO_MEMORY)?;
                if let Some(region) = self
                    .regions
                    .iter()
                    .find(|r| r.start != 0 && r.start < end && r.end > address)
                {
                    address = region.end;
                } else {
                    break;
                }
            }
        }
        let end = Self::linux_range(address, length)?;
        let file_end = address.checked_add(available).ok_or(INVALID)?;
        let regions = self.linux_regions(
            address,
            end,
            Some(Region {
                start: address,
                end,
                protection,
                file_end,
                file_node: node.checked_add(1).ok_or(INVALID)?,
            }),
        )?;
        Ok(FileMap {
            address,
            end,
            backed: available.min(length).div_ceil(PAGE_SIZE as u64) * PAGE_SIZE as u64,
            protection,
            regions,
        })
    }

    fn linux_leaf(&self, page: u64) -> Option<*mut u64> {
        if self.root == 0 {
            return None;
        }
        let mut table = self.root;
        for shift in [39, 30, 21, 12] {
            let entry = unsafe {
                direct(table)
                    .cast::<u64>()
                    .add(((page >> shift) & 511) as usize)
            };
            if unsafe { *entry } & PRESENT == 0 {
                return None;
            }
            if shift == 12 {
                return Some(entry);
            }
            table = unsafe { *entry } & ADDRESS_MASK;
        }
        None
    }

    pub fn linux_staging(&self) -> Result<Staging, i64> {
        let mut result = Staging(Self::EMPTY);
        result.0.group = self.group;
        result.0.limit = self.remaining();
        result.0.create()?;
        Ok(result)
    }

    pub fn linux_file_commit(
        &mut self,
        plan: FileMap,
        stage: &mut AddressSpace,
    ) -> Result<u64, i64> {
        const NEW: u64 = 1 << 9;
        let before = self.count;
        let old_limit = self.limit;
        self.limit = self
            .limit
            .checked_sub(stage.count)
            .filter(|&n| n >= self.count)
            .ok_or(NO_MEMORY)?;
        let result = (|| {
            for offset in (0..plan.backed).step_by(PAGE_SIZE) {
                let page = plan.address + offset;
                if self.linux_leaf(page).is_none() {
                    self.map(page, true, false)?;
                    let leaf = stage
                        .linux_leaf(REGION_START + offset)
                        .expect("staged file page");
                    unsafe {
                        *leaf |= NEW;
                    }
                }
            }
            Ok(())
        })();
        self.limit = old_limit;
        if let Err(error) = result {
            for offset in (0..plan.backed).step_by(PAGE_SIZE) {
                if stage
                    .linux_leaf(REGION_START + offset)
                    .is_some_and(|leaf| unsafe { *leaf } & NEW != 0)
                {
                    self.unmap(plan.address + offset);
                }
            }
            crate::log!(
                "minik: Linux file mmap rollback owned_before={} owned_after={}\n",
                before,
                self.count
            );
            return Err(error);
        }
        crate::smp::quiesce();
        for offset in (0..plan.end - plan.address).step_by(PAGE_SIZE) {
            let page = plan.address + offset;
            if offset >= plan.backed {
                self.unmap(page);
                continue;
            }
            let leaf = self.linux_leaf(page).expect("prepared file target");
            let source = stage
                .translate(REGION_START + offset, false)
                .expect("staged file bytes");
            unsafe {
                ptr::copy_nonoverlapping(direct(source), direct(*leaf & ADDRESS_MASK), PAGE_SIZE);
                *leaf = (*leaf & !(USER | WRITABLE | NX))
                    | if plan.protection == 0 { 0 } else { USER }
                    | if plan.protection & VM_WRITE != 0 {
                        WRITABLE
                    } else {
                        0
                    }
                    | if plan.protection & VM_EXEC != 0 {
                        0
                    } else {
                        NX
                    };
            }
        }
        crate::log!(
            "minik: Linux file mmap live={} owned={} staging={}\n",
            plan.regions.iter().filter(|r| r.start != 0).count(),
            self.count,
            stage.count
        );
        self.linux_install(plan.regions);
        Ok(plan.address)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn anonymous(start: u64, pages: u64, protection: u64) -> Region {
        Region {
            start,
            end: start + pages * PAGE_SIZE as u64,
            protection,
            ..EMPTY_REGION
        }
    }

    #[test]
    fn heap_growth_coalesces_only_compatible_regions() {
        let mut space = AddressSpace::EMPTY;
        let start = 0x10000000;
        let page = PAGE_SIZE as u64;
        for offset in 0..64 {
            let region = anonymous(start + offset * page, 1, VM_READ | VM_WRITE);
            space.regions = space
                .linux_regions(region.start, region.end, Some(region))
                .unwrap();
        }
        assert_eq!(space.regions.iter().filter(|r| r.start != 0).count(), 1);
        assert_eq!(space.regions[0].end, start + 64 * page);
        let readonly = anonymous(start + 64 * page, 1, VM_READ);
        space.regions = space
            .linux_regions(readonly.start, readonly.end, Some(readonly))
            .unwrap();
        assert_eq!(space.regions.iter().filter(|r| r.start != 0).count(), 2);
    }

    #[test]
    fn region_split_and_reservation_quota_fail_without_mutation() {
        let mut space = AddressSpace::EMPTY;
        let page = PAGE_SIZE as u64;
        for (index, region) in space.regions.iter_mut().enumerate() {
            *region = anonymous(REGION_START + index as u64 * 4 * page, 3, VM_READ);
        }
        assert!(matches!(
            space.linux_regions(REGION_START + page, REGION_START + 2 * page, None),
            Err(NO_MEMORY)
        ));
        assert_eq!(space.regions[0].end, REGION_START + 3 * page);
        assert_eq!(space.regions.iter().filter(|r| r.start != 0).count(), 32);

        space = AddressSpace::EMPTY;
        space.regions[0] = anonymous(REGION_START, 512, VM_READ);
        let extra = anonymous(REGION_START + 513 * page, 1, VM_READ);
        assert!(matches!(
            space.linux_regions(extra.start, extra.end, Some(extra)),
            Err(NO_MEMORY)
        ));
        assert_eq!(space.regions[1].start, 0);
    }

    #[test]
    fn split_file_mapping_preserves_eof_and_reference_identity() {
        let mut space = AddressSpace::EMPTY;
        let page = PAGE_SIZE as u64;
        let end = REGION_START + 3 * page;
        space.regions[0] = Region {
            file_node: 8,
            file_end: REGION_START + page + 1,
            ..anonymous(REGION_START, 3, VM_READ)
        };
        let next = space
            .linux_regions(REGION_START, REGION_START + page, None)
            .unwrap();
        let remainder = next[0];
        assert_eq!(remainder.start, REGION_START + page);
        assert_eq!(remainder.end, end);
        assert_eq!(remainder.file_node, 8);
        assert!(remainder.backed(REGION_START + page));
        assert!(!remainder.backed(REGION_START + 2 * page));
        assert!(matches!(
            space.linux_file_plan(0, page, VM_WRITE, false, 0, page),
            Err(INVALID)
        ));
    }
}
