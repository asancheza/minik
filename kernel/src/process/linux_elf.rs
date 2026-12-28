use super::*;

fn field<const N: usize>(data: &[u8], offset: usize) -> Result<[u8; N], i64> {
    data.get(offset..offset.checked_add(N).ok_or(INVALID)?)
        .ok_or(INVALID)?
        .try_into()
        .map_err(|_| INVALID)
}

pub(super) async fn load(
    space: &mut AddressSpace,
    executable: &fs::Executable,
    profile: crate::elf::Profile,
) -> Result<linux::Image, i64> {
    let length = executable.len().await?;
    let mut data = [0; 64];
    executable.read(0, &mut data).await?;
    let kind = u16::from_le_bytes(field(&data, 16)?);
    if data[..7] != *b"\x7fELF\x02\x01\x01"
        || !matches!(data[7], 0 | 3)
        || data[8] != 0
        || data[48..52] != [0; 4]
        || !matches!(kind, 2 | 3)
        || u16::from_le_bytes(field(&data, 18)?) != 62
        || u32::from_le_bytes(field(&data, 20)?) != 1
        || u16::from_le_bytes(field(&data, 52)?) != 64
        || u16::from_le_bytes(field(&data, 54)?) != 56
    {
        return Err(INVALID);
    }
    let bias = if kind == 3 { 0x400000 } else { 0 };
    let entry = u64::from_le_bytes(field(&data, 24)?)
        .checked_add(bias)
        .ok_or(INVALID)?;
    // Only planner metadata is normalized; the admitted file bytes stay original.
    data[16..18].copy_from_slice(&2u16.to_le_bytes());
    data[24..32].copy_from_slice(&entry.to_le_bytes());
    let mut plan = crate::elf::Plan::new(&data, length, profile)?;
    let mut phdr = 0;
    let mut tls = None;
    let mut dynamic = None;
    for index in 0..plan.headers {
        crate::jobs::bounded_step().await;
        let mut bytes = [0; 56];
        executable
            .read(plan.offset + index * 56, &mut bytes)
            .await?;
        let header_kind = u32::from_le_bytes(field(&bytes, 0)?);
        let flags = u32::from_le_bytes(field(&bytes, 4)?);
        if !matches!(
            header_kind,
            0 | 1 | 2 | 4 | 6 | 7 | 0x6474e550 | 0x6474e551 | 0x6474e552
        ) || header_kind == 2 && kind != 3
            || header_kind == 0x6474e551 && flags & 1 != 0
            || header_kind == 1 && flags & 4 == 0
        {
            return Err(INVALID);
        }
        let address = u64::from_le_bytes(field(&bytes, 16)?)
            .checked_add(bias)
            .ok_or(INVALID)?;
        let offset = u64::from_le_bytes(field(&bytes, 8)?);
        let file_bytes = u64::from_le_bytes(field(&bytes, 32)?);
        let memory_bytes = u64::from_le_bytes(field(&bytes, 40)?);
        let alignment = u64::from_le_bytes(field(&bytes, 48)?);
        if header_kind == 2 {
            if dynamic.is_some()
                || file_bytes == 0
                || file_bytes % 16 != 0
                || file_bytes > memory_bytes
                || offset.checked_add(file_bytes).ok_or(INVALID)? > length as u64
            {
                return Err(INVALID);
            }
            dynamic = Some((address, offset, file_bytes));
        }
        if header_kind == 7 {
            if tls.is_some()
                || file_bytes > memory_bytes
                || memory_bytes > 512 * PAGE_SIZE as u64
                || !(0x400000..0x1000000).contains(&address)
                || alignment > PAGE_SIZE as u64
                || alignment > 1 && !alignment.is_power_of_two()
                || offset.checked_add(file_bytes).ok_or(INVALID)? > length as u64
            {
                return Err(INVALID);
            }
            tls = Some((address, offset, file_bytes));
        }
        if header_kind == 1 {
            if alignment > 1 && (!alignment.is_power_of_two() || bias % alignment != 0) {
                return Err(INVALID);
            }
            if offset <= plan.offset as u64
                && offset.checked_add(file_bytes).ok_or(INVALID)?
                    >= (plan.offset + plan.headers * 56) as u64
            {
                phdr = address
                    .checked_add(plan.offset as u64 - offset)
                    .ok_or(INVALID)?;
            }
            bytes[16..24].copy_from_slice(&address.to_le_bytes());
            plan.push(&bytes, length)?;
        }
    }
    plan.validate_budget(profile)?;
    let actual = plan.required_pages(0)?;
    if memory::stats().1 < actual.saturating_sub(space.owned() as usize) {
        return Err(NO_MEMORY);
    }
    let contained = |item: (u64, u64, u64)| {
        let (address, offset, size) = item;
        plan.segments[..plan.count].iter().any(|segment| {
            address >= segment.address
                && address.checked_add(size).is_some_and(|end| {
                    segment
                        .address
                        .checked_add(segment.file_bytes)
                        .is_some_and(|last| end <= last)
                })
                && segment.offset.checked_add(address - segment.address) == Some(offset)
        })
    };
    if phdr == 0
        || !plan.segments[..plan.count].iter().any(|segment| {
            segment.flags & 1 != 0
                && segment.address <= entry
                && entry < segment.address + segment.file_bytes
        })
        || dynamic.is_some_and(|item| !contained(item))
        || tls.is_some_and(|item| !contained(item))
    {
        return Err(INVALID);
    }
    let mut contents = [0; PAGE_SIZE];
    for segment in &plan.segments[..plan.count] {
        let first = segment.address & !(PAGE_SIZE as u64 - 1);
        let end =
            (segment.address + segment.memory_bytes).div_ceil(PAGE_SIZE as u64) * PAGE_SIZE as u64;
        for page in (first..end).step_by(PAGE_SIZE) {
            crate::jobs::bounded_step().await;
            space.map(page, segment.flags & 2 != 0, segment.flags & 1 != 0)?;
        }
        let mut copied = 0;
        while copied < segment.file_bytes as usize {
            crate::jobs::bounded_step().await;
            let destination = segment.address + copied as u64;
            let count = (PAGE_SIZE - destination as usize % PAGE_SIZE)
                .min(segment.file_bytes as usize - copied);
            executable
                .read(segment.offset as usize + copied, &mut contents[..count])
                .await?;
            unsafe {
                ptr::copy_nonoverlapping(
                    contents.as_ptr(),
                    memory::direct(space.translate(destination, false)?),
                    count,
                );
            }
            copied += count;
        }
        space.linux_image_segment(first, end - first)?;
    }
    for page in ((STACK_TOP - STACK_PAGES * PAGE_SIZE as u64)..STACK_TOP).step_by(PAGE_SIZE) {
        space.map(page, true, false)?;
    }
    Ok(linux::Image {
        entry,
        phdr,
        phnum: plan.headers as u64,
        stack_pages: STACK_PAGES,
    })
}
