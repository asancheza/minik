//! Gate-serialized modern PCI VirtIO-GPU, one polled/fenced control queue.
use crate::{
    clock, gpu_protocol as wire,
    io::{inl, outl, outw},
    memory,
};
use core::{
    ptr,
    sync::atomic::{fence, Ordering},
};
use minik_abi::*;

const PAGES: usize = 4;
const QUEUE: usize = 64;
const COMMAND: u64 = 8192;
const RESPONSE: u64 = 12288;
const LIMIT: usize = 4096;

#[derive(Clone, Copy, Default)]
struct Texture {
    id: u32,
    width: u64,
    height: u64,
}

struct Device {
    common: *mut u8,
    notify: *mut u8,
    notify_offset: u16,
    config: *mut u8,
    dma: u64,
    available: u16,
    used: u16,
    sequence: u64,
    reply_length: usize,
    capabilities: u64,
    error: i64,
    owner: u64,
    context: bool,
    vertices: bool,
    output: Texture,
    textures: [Texture; GPU_MAX_TEXTURES],
    next_id: u32,
    bytes: u64,
}

static mut DEVICE: Option<Device> = None;
static mut ERROR: i64 = UNAVAILABLE;

unsafe fn pci(slot: u8, function: u8, register: u8) -> u32 {
    outl(
        0xcf8,
        0x8000_0000 | u32::from(slot) << 11 | u32::from(function) << 8 | u32::from(register & 0xfc),
    );
    inl(0xcfc)
}

unsafe fn r16(p: *mut u8, offset: usize) -> u16 {
    p.add(offset).cast::<u16>().read_volatile()
}
unsafe fn r32(p: *mut u8, offset: usize) -> u32 {
    p.add(offset).cast::<u32>().read_volatile()
}
unsafe fn w16(p: *mut u8, offset: usize, value: u16) {
    p.add(offset).cast::<u16>().write_volatile(value)
}
unsafe fn w32(p: *mut u8, offset: usize, value: u32) {
    p.add(offset).cast::<u32>().write_volatile(value)
}
unsafe fn w64(p: *mut u8, offset: usize, value: u64) {
    p.add(offset).cast::<u64>().write_volatile(value)
}

unsafe fn region(slot: u8, function: u8, cap: u8, minimum: u32) -> Result<(*mut u8, u32), i64> {
    let header = pci(slot, function, cap);
    let bar = (pci(slot, function, cap + 4) & 255) as u8;
    let offset = pci(slot, function, cap + 8);
    let length = pci(slot, function, cap + 12);
    if header >> 16 & 255 < 16
        || bar > 5
        || length < minimum
        || length > 65536
        || offset & 7 != 0
        || offset.checked_add(length).ok_or(INVALID)? > 16 * 1024 * 1024
    {
        return Err(INVALID);
    }
    let low = pci(slot, function, 0x10 + bar * 4);
    if low & 1 != 0 || !matches!(low & 6, 0 | 4) || low & 6 == 4 && bar == 5 {
        return Err(INVALID);
    }
    let base = u64::from(low & !15)
        | if low & 6 == 4 {
            u64::from(pci(slot, function, 0x14 + bar * 4)) << 32
        } else {
            0
        };
    let start = base.checked_add(u64::from(offset)).ok_or(INVALID)?;
    let end = start.checked_add(u64::from(length)).ok_or(INVALID)?;
    let direct_end = (memory::direct(0) as u64)
        .checked_add(end - 1)
        .ok_or(INVALID)?;
    if base == 0 || end > 1 << 52 || direct_end < 0xffff_8000_0000_0000 {
        return Err(INVALID);
    }
    for page in (start & !4095..end.next_multiple_of(4096)).step_by(4096) {
        memory::map_device(page);
    }
    Ok((memory::direct(start), length))
}

pub fn init() {
    match unsafe { initialize() } {
        Ok(device) => unsafe {
            DEVICE = Some(device);
            ERROR = 0;
        },
        Err(error) => {
            unsafe {
                ERROR = error;
            }
            crate::log!(
                "gpu: unavailable error={}; CPU Limine path retained\n",
                error
            );
        }
    }
}

unsafe fn initialize() -> Result<Device, i64> {
    let mut found = None;
    for slot in 0..32 {
        for function in 0..8 {
            if pci(slot, function, 0) == 0x1050_1af4 {
                if found.is_some() {
                    return Err(INVALID);
                }
                found = Some((slot, function));
            }
        }
    }
    let (slot, function) = found.ok_or(UNAVAILABLE)?;
    if pci(slot, function, 4) & (1 << 20) == 0 {
        return Err(INVALID);
    }
    let mut common: *mut u8 = ptr::null_mut();
    let mut notify: *mut u8 = ptr::null_mut();
    let mut config: *mut u8 = ptr::null_mut();
    let mut multiplier = 0;
    let mut notify_length = 0;
    let mut cap = (pci(slot, function, 0x34) & 255) as u8;
    let mut seen = [false; 256];
    while cap != 0 {
        if cap < 0x40 || cap & 3 != 0 || cap > 0xec || seen[cap as usize] {
            return Err(INVALID);
        }
        seen[cap as usize] = true;
        let header = pci(slot, function, cap);
        if header & 255 == 9 {
            match header >> 24 {
                1 => {
                    if !common.is_null() {
                        return Err(INVALID);
                    }
                    common = region(slot, function, cap, 56)?.0;
                }
                2 => {
                    if !notify.is_null() || header >> 16 & 255 < 20 {
                        return Err(INVALID);
                    }
                    (notify, notify_length) = region(slot, function, cap, 2)?;
                    multiplier = pci(slot, function, cap + 16);
                }
                4 => {
                    if !config.is_null() {
                        return Err(INVALID);
                    }
                    config = region(slot, function, cap, 16)?.0;
                }
                _ => {}
            }
        }
        cap = (header >> 8 & 255) as u8;
    }
    if common.is_null() || notify.is_null() || config.is_null() {
        return Err(UNAVAILABLE);
    }
    let command = pci(slot, function, 4) as u16;
    outw(0xcfc, command | 6 | 1 << 10); // Memory, bus master, poll-only.
    common.add(20).write_volatile(0);
    let mut reset = false;
    for _ in 0..100_000 {
        if common.add(20).read_volatile() == 0 {
            reset = true;
            break;
        }
        core::hint::spin_loop();
    }
    if !reset {
        return Err(TIMED_OUT);
    }
    common.add(20).write_volatile(3);
    let result = (|| {
        w32(common, 0, 1);
        if r32(common, 4) & 1 == 0 {
            return Err(UNAVAILABLE);
        }
        w32(common, 0, 0);
        let virgl = r32(common, 4) & 1;
        w32(common, 8, 0);
        w32(common, 12, virgl);
        w32(common, 8, 1);
        w32(common, 12, 1);
        common.add(20).write_volatile(11);
        if common.add(20).read_volatile() & 8 == 0 {
            return Err(UNAVAILABLE);
        }
        w16(common, 16, u16::MAX);
        if r16(common, 18) == 0 {
            return Err(UNAVAILABLE);
        }
        w16(common, 22, 0);
        if r16(common, 24) < QUEUE as u16 || r16(common, 28) != 0 {
            return Err(INVALID);
        }
        w16(common, 24, QUEUE as u16);
        if r16(common, 24) != QUEUE as u16 {
            return Err(UNAVAILABLE);
        }
        w16(common, 26, u16::MAX);
        let offset = u32::from(r16(common, 30))
            .checked_mul(multiplier)
            .ok_or(INVALID)?;
        if offset & 1 != 0 || offset.checked_add(2).ok_or(INVALID)? > notify_length {
            return Err(INVALID);
        }
        let dma = memory::allocate_dma_pages(PAGES)?;
        w64(common, 32, dma);
        w64(common, 40, dma + 2048);
        w64(common, 48, dma + 4096);
        w16(memory::direct(dma), 2048, 1); // Suppress interrupts.
        w16(common, 28, 1);
        if r16(common, 28) != 1 {
            return Err(UNAVAILABLE);
        }
        common.add(20).write_volatile(15);
        Ok(Device {
            common,
            notify: notify.add(offset as usize),
            notify_offset: r16(common, 30),
            config,
            dma,
            available: 0,
            used: 0,
            sequence: 0,
            reply_length: 0,
            capabilities: GPU_VIRTUAL_2D,
            error: 0,
            owner: 0,
            context: false,
            vertices: false,
            output: Texture::default(),
            textures: [Texture::default(); GPU_MAX_TEXTURES],
            next_id: 3,
            bytes: 0,
        })
    })();
    let mut device = match result {
        Ok(device) => device,
        Err(error) => {
            common.add(20).write_volatile(0);
            return Err(error);
        }
    };
    device.send(0x100, 0, &[], 0x1101, 408)?;
    crate::log!(
        "gpu: modern PCI virtual-2D transport; DMA={} pages; NOT physical GPU proof\n",
        PAGES
    );
    if r32(common, 12) != 1 {
        return Err(INVALID);
    }
    w32(common, 0, 0);
    // The negotiated bit, not merely the offered bit, controls 3D commands.
    w32(common, 8, 0);
    if r32(common, 12) & 1 != 0 {
        match device.capset() {
            Ok(()) => {
                device.capabilities |= GPU_VIRGL;
                crate::log!(
                    "gpu: VirGL v1 BGRA sampler/render supported; host acceleration unverified\n"
                );
            }
            Err(error) => {
                device.error = error;
                crate::log!("gpu: VirGL capset rejected error={}; CPU fallback\n", error);
            }
        }
    } else {
        device.error = UNAVAILABLE;
        crate::log!("gpu: device has no VirGL; virtual-2D is NOT accelerated composition\n");
    }
    Ok(device)
}

impl Device {
    fn fail(&mut self, error: i64) -> i64 {
        self.error = error;
        self.capabilities = 0;
        // Reset stops DMA before command storage can ever be reused.
        unsafe {
            self.common.add(20).write_volatile(0);
        }
        crate::log!(
            "gpu: transport reset error={}; CPU fallback required\n",
            error
        );
        error
    }

    fn restore_cpu(&mut self) -> Result<(), i64> {
        let capabilities = self.capabilities;
        unsafe {
            self.common.add(20).write_volatile(0);
            let mut stopped = false;
            for _ in 0..100_000 {
                if self.common.add(20).read_volatile() == 0 {
                    stopped = true;
                    break;
                }
                core::hint::spin_loop();
            }
            if !stopped {
                return Err(self.fail(TIMED_OUT));
            }
            // Reset restores the legacy VGA scanout and releases host objects.
            // Re-arm only the already reserved queue; never allocate on close.
            ptr::write_bytes(memory::direct(self.dma), 0, PAGES * PAGE_SIZE);
            self.available = 0;
            self.used = 0;
            self.reply_length = 0;
            if capabilities == 0 {
                return Ok(());
            }
            self.common.add(20).write_volatile(3);
            w32(self.common, 8, 0);
            w32(self.common, 12, u32::from(capabilities & GPU_VIRGL != 0));
            w32(self.common, 8, 1);
            w32(self.common, 12, 1);
            self.common.add(20).write_volatile(11);
            if self.common.add(20).read_volatile() & 8 == 0 {
                return Err(self.fail(UNAVAILABLE));
            }
            w16(self.common, 16, u16::MAX);
            w16(self.common, 22, 0);
            w16(self.common, 24, QUEUE as u16);
            w16(self.common, 26, u16::MAX);
            if r16(self.common, 24) != QUEUE as u16 || r16(self.common, 30) != self.notify_offset {
                return Err(self.fail(UNAVAILABLE));
            }
            w64(self.common, 32, self.dma);
            w64(self.common, 40, self.dma + 2048);
            w64(self.common, 48, self.dma + 4096);
            w16(memory::direct(self.dma), 2048, 1);
            w16(self.common, 28, 1);
            self.common.add(20).write_volatile(15);
        }
        Ok(())
    }

    fn reply(&self, offset: usize) -> u32 {
        assert!(offset + 4 <= self.reply_length && offset & 3 == 0);
        unsafe { r32(memory::direct(self.dma + RESPONSE), offset) }
    }

    fn send(
        &mut self,
        kind: u32,
        context: u32,
        payload: &[u32],
        expected: u32,
        minimum: usize,
    ) -> Result<(), i64> {
        if self.capabilities == 0 {
            return Err(self.error);
        }
        if unsafe { self.common.add(20).read_volatile() } & 0xc0 != 0 {
            return Err(self.fail(UNAVAILABLE));
        }
        let length = 24 + payload.len() * 4;
        if length > LIMIT || minimum > LIMIT {
            return Err(INVALID);
        }
        self.sequence = self
            .sequence
            .checked_add(1)
            .filter(|value| *value <= i32::MAX as u64)
            .ok_or(QUOTA)?;
        // Destroy/scanout-disable can remove the current host GL context.
        // Prior rendering is fenced; these final control operations use their
        // synchronous virtqueue acknowledgements.
        let fenced = kind != 0x201 && !(kind == 0x103 && payload.last() == Some(&0));
        unsafe {
            let cmd = memory::direct(self.dma + COMMAND);
            ptr::write_bytes(cmd, 0, LIMIT);
            ptr::write_bytes(memory::direct(self.dma + RESPONSE), 0, LIMIT);
            w32(cmd, 0, kind);
            w32(cmd, 4, u32::from(fenced));
            w64(cmd, 8, self.sequence);
            w32(cmd, 16, context);
            for (index, word) in payload.iter().enumerate() {
                w32(cmd, 24 + index * 4, *word);
            }
            let ring = memory::direct(self.dma);
            w64(ring, 0, self.dma + COMMAND);
            w32(ring, 8, length as u32);
            w16(ring, 12, 1);
            w16(ring, 14, 1);
            w64(ring, 16, self.dma + RESPONSE);
            w32(ring, 24, LIMIT as u32);
            w16(ring, 28, 2);
            w16(ring, 30, 0);
            w16(
                ring,
                2052 + usize::from(self.available % QUEUE as u16) * 2,
                0,
            );
            fence(Ordering::Release);
            self.available = self.available.wrapping_add(1);
            w16(ring, 2050, self.available);
            fence(Ordering::SeqCst);
            w16(self.notify, 0, 0);
            let start = clock::millis();
            let mut completed = false;
            for _ in 0..5_000_000 {
                let index = r16(ring, 4098);
                if index != self.used {
                    if index != self.used.wrapping_add(1) {
                        return Err(self.fail(INVALID));
                    }
                    completed = true;
                    break;
                }
                if clock::millis().saturating_sub(start) > 250 {
                    break;
                }
                core::hint::spin_loop();
            }
            if !completed {
                crate::log!(
                    "gpu: command timeout kind={:#x} fence={} sequence={}\n",
                    kind,
                    fenced,
                    self.sequence
                );
                return Err(self.fail(TIMED_OUT));
            }
            fence(Ordering::Acquire);
            let used = 4100 + usize::from(self.used % QUEUE as u16) * 8;
            let id = r32(ring, used);
            let written = r32(ring, used + 4) as usize;
            self.used = self.used.wrapping_add(1);
            if id != 0 || !(24..=LIMIT).contains(&written) {
                return Err(self.fail(INVALID));
            }
            self.reply_length = written;
            let reply = memory::direct(self.dma + RESPONSE);
            if fenced
                && (r32(reply, 4) & 1 == 0
                    || reply.add(8).cast::<u64>().read_volatile() != self.sequence)
            {
                return Err(self.fail(INVALID));
            }
            let actual = r32(reply, 0);
            if actual != expected {
                crate::log!("gpu: command={:#x} response={:#x}\n", kind, actual);
                return Err(if actual == 0x1201 { NO_MEMORY } else { INVALID });
            }
            if written < minimum {
                return Err(self.fail(INVALID));
            }
        }
        Ok(())
    }

    fn capset(&mut self) -> Result<(), i64> {
        let count = unsafe { r32(self.config, 12) };
        if count == 0 || count > 16 {
            return Err(UNAVAILABLE);
        }
        for index in 0..count {
            self.send(0x108, 0, &[index, 0], 0x1102, 40)?;
            let id = self.reply(24);
            let version = self.reply(28);
            let size = self.reply(32) as usize;
            if id != 1 {
                continue;
            }
            if version < 1 || !(308..=LIMIT - 24).contains(&size) {
                return Err(UNAVAILABLE);
            }
            self.send(0x109, 0, &[1, 1], 0x1103, 24 + 308)?;
            // v1: max_version, sampler[16], render[16]. BGRA8 must work in both.
            if self.reply(24) < 1
                || self.reply(28) & 2 == 0
                || self.reply(92) & 2 == 0
                || self.reply(288) < 130
            {
                return Err(UNAVAILABLE);
            }
            return Ok(());
        }
        Err(UNAVAILABLE)
    }

    fn submit(&mut self, stream: &wire::Stream) -> Result<(), i64> {
        let mut payload = [0u32; 1020];
        if stream.len + 2 > payload.len() {
            return Err(INVALID);
        }
        payload[0] = stream.len as u32 * 4;
        payload[2..2 + stream.len].copy_from_slice(&stream.words[..stream.len]);
        self.send(0x207, wire::CONTEXT, &payload[..2 + stream.len], 0x1100, 24)
    }

    fn resource(&mut self, texture: Texture, output: bool) -> Result<(), i64> {
        let bind = 2 | 8 | if output { 1 << 18 } else { 0 };
        self.send(
            0x204,
            0,
            &[
                texture.id,
                2,
                wire::FORMAT,
                bind,
                texture.width as u32,
                texture.height as u32,
                1,
                1,
                0,
                0,
                1,
                0,
            ],
            0x1100,
            24,
        )?;
        let result = (|| {
            self.send(0x202, wire::CONTEXT, &[texture.id, 0], 0x1100, 24)?;
            let mut stream = wire::Stream::new();
            stream.clear_texture(texture.id, 0, output);
            stream.end_frame();
            self.submit(&stream)?;
            let mut pixel = [0];
            self.read_pixels(texture.id, 0, 0, &mut pixel)?;
            if pixel[0] != if output { 0xff000000 } else { 0 } {
                crate::log!(
                    "gpu: resource initialization readback failed id={} actual={:#x}\n",
                    texture.id,
                    pixel[0]
                );
                return Err(UNAVAILABLE);
            }
            Ok(())
        })();
        if let Err(error) = result {
            if let Err(cleanup) = self.unref(texture.id) {
                crate::log!("gpu: resource rollback error={}\n", cleanup);
            }
            return Err(error);
        }
        Ok(())
    }

    fn unref(&mut self, id: u32) -> Result<(), i64> {
        let detach = self.send(0x203, wire::CONTEXT, &[id, 0], 0x1100, 24);
        let unref = self.send(0x102, 0, &[id, 0], 0x1100, 24);
        detach.and(unref)
    }

    fn scanout(&mut self, id: u32) -> Result<(), i64> {
        self.send(
            0x103,
            0,
            &[
                0,
                0,
                if id == 0 { 0 } else { self.output.width as u32 },
                if id == 0 {
                    0
                } else {
                    self.output.height as u32
                },
                0,
                id,
            ],
            0x1100,
            24,
        )
    }

    fn flush(&mut self) -> Result<(), i64> {
        self.send(
            0x104,
            0,
            &[
                0,
                0,
                self.output.width as u32,
                self.output.height as u32,
                wire::OUTPUT,
                0,
            ],
            0x1100,
            24,
        )
    }

    fn read_pixels(
        &mut self,
        resource: u32,
        x: u32,
        y: u32,
        pixels: &mut [u32],
    ) -> Result<(), i64> {
        if pixels.is_empty() || pixels.len() > GPU_MAX_READBACK {
            return Err(INVALID);
        }
        // Fixed unused DMA gap between descriptors and available ring.
        let address = self.dma + 1024;
        let length = pixels.len() as u32 * 4;
        for index in 0..pixels.len() {
            unsafe {
                w32(memory::direct(address), index * 4, 0xdeadc0de);
            }
        }
        self.send(
            0x106,
            0,
            &[
                resource,
                1,
                address as u32,
                (address >> 32) as u32,
                length,
                0,
            ],
            0x1100,
            24,
        )?;
        let transfer = self.send(
            0x206,
            wire::CONTEXT,
            &[
                x,
                y,
                0,
                pixels.len() as u32,
                1,
                1,
                0,
                0,
                resource,
                0,
                length,
                length,
            ],
            0x1100,
            24,
        );
        let detach = self.send(0x107, 0, &[resource, 0], 0x1100, 24);
        transfer.and(detach)?;
        for (index, pixel) in pixels.iter_mut().enumerate() {
            *pixel = unsafe { r32(memory::direct(address), index * 4) };
        }
        Ok(())
    }

    fn owned(&self, pid: u64) -> Result<(), i64> {
        crate::display::check(pid)?;
        if self.owner == pid && pid != 0 {
            Ok(())
        } else {
            Err(PERMISSION)
        }
    }

    fn texture(&self, handle: u64) -> Result<Texture, i64> {
        self.textures
            .iter()
            .copied()
            .find(|t| t.id != 0 && u64::from(t.id) == handle)
            .ok_or(INVALID)
    }
}

pub fn info() -> GpuInfo {
    unsafe {
        GpuInfo {
            capabilities: DEVICE.as_ref().map_or(0, |d| d.capabilities),
            max_dimension: wire::MAX_DIMENSION,
            max_textures: GPU_MAX_TEXTURES as u64,
            max_layers: GPU_MAX_LAYERS as u64,
            max_bytes: GPU_MAX_BYTES,
            max_upload: GPU_MAX_UPLOAD as u64,
            error: DEVICE.as_ref().map_or(ERROR, |d| d.error),
        }
    }
}

pub fn open(pid: u64, width: u64, height: u64) -> Result<(), i64> {
    crate::display::check(pid)?;
    let size = wire::bytes(width, height).ok_or(INVALID)?;
    let d = unsafe { DEVICE.as_mut().ok_or(UNAVAILABLE)? };
    if d.owner != 0 {
        return Err(BUSY);
    }
    if d.capabilities & GPU_VIRGL == 0 {
        return Err(UNAVAILABLE);
    }
    d.send(0x200, wire::CONTEXT, &[0; 18], 0x1100, 24)?;
    d.context = true;
    d.owner = pid;
    d.output = Texture {
        id: wire::OUTPUT,
        width,
        height,
    };
    let result = (|| {
        d.resource(d.output, true)?;
        d.bytes = size + wire::VERTEX_BYTES;
        d.send(
            0x204,
            0,
            &[
                wire::VERTICES,
                0,
                64,
                16,
                wire::VERTEX_BYTES as u32,
                1,
                1,
                1,
                0,
                0,
                0,
                0,
            ],
            0x1100,
            24,
        )?;
        d.vertices = true;
        d.send(0x202, wire::CONTEXT, &[wire::VERTICES, 0], 0x1100, 24)?;
        let mut pipeline = wire::Stream::new();
        pipeline.pipeline();
        d.submit(&pipeline)?;
        Ok(())
    })();
    let result = result.and_then(|_| {
        verify_pipeline(pid)?;
        let d = unsafe { DEVICE.as_mut().ok_or(UNAVAILABLE)? };
        d.scanout(wire::OUTPUT)?;
        d.flush()
    });
    if let Err(error) = result {
        if let Err(cleanup) = close(pid) {
            crate::log!("gpu: open rollback error={}\n", cleanup);
        }
        return Err(error);
    }
    crate::log!(
        "gpu: compositor acquired pid={} {}x{} VirGL pixel-verified; physical-host state unverified\n",
        pid,
        width,
        height
    );
    Ok(())
}

fn verify_pipeline(pid: u64) -> Result<(), i64> {
    // A host may acknowledge SUBMIT_3D even when its renderer rejected the
    // stream. Verify real pixels before changing the visible scanout.
    let texture = create(
        pid,
        GpuTexture {
            width: 2,
            height: 1,
            handle: 0,
        },
    )?;
    let result = (|| {
        upload(
            pid,
            GpuUpload {
                handle: texture.handle,
                x: 0,
                y: 0,
                count: 2,
                pixels: 0,
            },
            &[0xffff0000, 0x8000ff00],
        )?;
        let red = GpuLayer {
            handle: texture.handle,
            source_width: 1,
            source_height: 1,
            width: 1,
            height: 1,
            ..GpuLayer::default()
        };
        let green = GpuLayer {
            source_x: 1,
            alpha: 1,
            ..red
        };
        present(pid, 255, &[red, green])?;
        let mut pixels = [0u32; 1];
        readback(
            pid,
            GpuReadback {
                x: 0,
                y: 0,
                count: 1,
                pixels: 0,
            },
            &mut pixels,
        )?;
        let rgb = pixels[0] & 0xffffff;
        if !((126..=128).contains(&(rgb >> 16))
            && (127..=129).contains(&(rgb >> 8 & 255))
            && rgb & 255 == 0)
        {
            crate::log!(
                "gpu: renderer self-test failed actual={:#x}; CPU fallback required\n",
                rgb
            );
            return Err(UNAVAILABLE);
        }
        present(pid, 0, &[])
    })();
    let cleanup = destroy(pid, texture.handle);
    result.and(cleanup)
}

pub fn create(pid: u64, request: GpuTexture) -> Result<GpuTexture, i64> {
    let d = unsafe { DEVICE.as_mut().ok_or(UNAVAILABLE)? };
    d.owned(pid)?;
    if request.handle != 0 {
        return Err(INVALID);
    }
    let bytes = wire::bytes(request.width, request.height).ok_or(INVALID)?;
    let next_bytes = d.bytes.checked_add(bytes).ok_or(QUOTA)?;
    if next_bytes > GPU_MAX_BYTES {
        return Err(QUOTA);
    }
    let slot = d.textures.iter().position(|t| t.id == 0).ok_or(QUOTA)?;
    let id = d.next_id;
    d.next_id = id.checked_add(1).ok_or(QUOTA)?;
    let texture = Texture {
        id,
        width: request.width,
        height: request.height,
    };
    d.resource(texture, false)?;
    d.textures[slot] = texture;
    d.bytes = next_bytes;
    Ok(GpuTexture {
        handle: u64::from(id),
        ..request
    })
}

pub fn validate_upload(pid: u64, request: GpuUpload) -> Result<(), i64> {
    let d = unsafe { DEVICE.as_ref().ok_or(UNAVAILABLE)? };
    d.owned(pid)?;
    let t = d.texture(request.handle)?;
    if request.count > GPU_MAX_UPLOAD as u64
        || !wire::rect(t.width, t.height, request.x, request.y, request.count, 1)
    {
        return Err(INVALID);
    }
    Ok(())
}

pub fn upload(pid: u64, request: GpuUpload, pixels: &[u32]) -> Result<(), i64> {
    validate_upload(pid, request)?;
    if pixels.len() as u64 != request.count {
        return Err(INVALID);
    }
    let d = unsafe { DEVICE.as_mut().ok_or(UNAVAILABLE)? };
    let t = d.texture(request.handle)?;
    let mut stream = wire::Stream::new();
    stream.upload(
        t.id,
        pixels.len() as u32,
        request.x as u32,
        request.y as u32,
        pixels,
    );
    d.submit(&stream)
}

pub fn validate_upload_block(pid: u64, request: GpuUploadBlock) -> Result<(), i64> {
    let d = unsafe { DEVICE.as_ref().ok_or(UNAVAILABLE)? };
    d.owned(pid)?;
    let t = d.texture(request.handle)?;
    pixel_block_len(request.width, request.height, request.stride).ok_or(INVALID)?;
    if !wire::rect(t.width, t.height, request.x, request.y, request.width, request.height) {
        return Err(INVALID);
    }
    Ok(())
}

pub fn upload_block(pid: u64, request: GpuUploadBlock, pixels: &[u32]) -> Result<(), i64> {
    validate_upload_block(pid, request)?;
    if Some(pixels.len()) != pixel_block_len(request.width, request.height, request.stride) {
        return Err(INVALID);
    }
    let d = unsafe { DEVICE.as_mut().ok_or(UNAVAILABLE)? };
    let t = d.texture(request.handle)?;
    // Keep the existing 4 KiB command/transport bound, packing several rows
    // when possible rather than fencing every individual scanline.
    let mut row = 0;
    while row < request.height as usize {
        let width = request.width as usize;
        if width > GPU_MAX_UPLOAD {
            let start = row * request.stride as usize;
            for (part, pixels) in pixels[start..start + width].chunks(GPU_MAX_UPLOAD).enumerate() {
                let mut stream = wire::Stream::new();
                stream.upload(t.id, pixels.len() as u32,
                    request.x as u32 + (part * GPU_MAX_UPLOAD) as u32,
                    request.y as u32 + row as u32, pixels);
                d.submit(&stream)?;
            }
            row += 1;
        } else {
            let rows = (GPU_MAX_UPLOAD / width).min(request.height as usize - row);
            let mut stream = wire::Stream::new();
            // Row padding is bounded but must never become texture data.
            let mut packed = [0u32; GPU_MAX_UPLOAD];
            for offset in 0..rows {
                let start = (row + offset) * request.stride as usize;
                packed[offset * width..(offset + 1) * width]
                    .copy_from_slice(&pixels[start..start + width]);
            }
            stream.upload_block(t.id, request.x as u32, request.y as u32 + row as u32,
                width as u32, rows as u32, &packed[..rows * width]);
            d.submit(&stream)?;
            row += rows;
        }
    }
    Ok(())
}

pub fn present(pid: u64, clear: u64, layers: &[GpuLayer]) -> Result<(), i64> {
    let d = unsafe { DEVICE.as_mut().ok_or(UNAVAILABLE)? };
    d.owned(pid)?;
    if clear > 0xff_ffff || layers.len() > GPU_MAX_LAYERS {
        return Err(INVALID);
    }
    // Validate the entire scene before issuing any renderer commands.
    for layer in layers {
        let t = d.texture(layer.handle)?;
        if layer.alpha > 1
            || !wire::rect(
                t.width,
                t.height,
                layer.source_x,
                layer.source_y,
                layer.source_width,
                layer.source_height,
            )
            || !wire::rect(
                d.output.width,
                d.output.height,
                layer.x,
                layer.y,
                layer.width,
                layer.height,
            )
        {
            return Err(INVALID);
        }
    }
    let mut stream = wire::Stream::new();
    stream.clear(clear as u32);
    d.submit(&stream)?;
    for layer in layers {
        let texture = d.texture(layer.handle)?;
        let mut quad = wire::Stream::new();
        quad.quad(
            layer.handle as u32,
            [texture.width as u32, texture.height as u32],
            [d.output.width as u32, d.output.height as u32],
            [
                layer.source_x as u32,
                layer.source_y as u32,
                layer.source_width as u32,
                layer.source_height as u32,
            ],
            [
                layer.x as u32,
                layer.y as u32,
                layer.width as u32,
                layer.height as u32,
            ],
            layer.alpha != 0,
        );
        d.submit(&quad)?;
    }
    let mut end = wire::Stream::new();
    end.end_frame();
    d.submit(&end)?;
    d.flush()
}

pub fn validate_readback(pid: u64, request: GpuReadback) -> Result<(), i64> {
    let d = unsafe { DEVICE.as_ref().ok_or(UNAVAILABLE)? };
    d.owned(pid)?;
    if request.count > GPU_MAX_READBACK as u64
        || !wire::rect(
            d.output.width,
            d.output.height,
            request.x,
            request.y,
            request.count,
            1,
        )
    {
        return Err(INVALID);
    }
    Ok(())
}

pub fn readback(pid: u64, request: GpuReadback, pixels: &mut [u32]) -> Result<(), i64> {
    validate_readback(pid, request)?;
    if pixels.len() as u64 != request.count {
        return Err(INVALID);
    }
    let d = unsafe { DEVICE.as_mut().ok_or(UNAVAILABLE)? };
    d.read_pixels(wire::OUTPUT, request.x as u32, request.y as u32, pixels)
}

pub fn destroy(pid: u64, handle: u64) -> Result<(), i64> {
    let d = unsafe { DEVICE.as_mut().ok_or(UNAVAILABLE)? };
    d.owned(pid)?;
    let t = d.texture(handle)?;
    d.unref(t.id)?;
    let slot = d
        .textures
        .iter()
        .position(|v| v.id == t.id)
        .ok_or(INVALID)?;
    d.textures[slot] = Texture::default();
    d.bytes -= wire::bytes(t.width, t.height).ok_or(INVALID)?;
    Ok(())
}

pub fn close(pid: u64) -> Result<(), i64> {
    let d = unsafe { DEVICE.as_mut().ok_or(UNAVAILABLE)? };
    d.owned(pid)?;
    let mut result = d.scanout(0);
    for index in 0..GPU_MAX_TEXTURES {
        if d.textures[index].id != 0 {
            let cleanup = d.unref(d.textures[index].id);
            result = result.and(cleanup);
        }
    }
    if d.bytes != 0 {
        let cleanup = d.unref(wire::OUTPUT);
        result = result.and(cleanup);
    }
    if d.vertices {
        let cleanup = d.unref(wire::VERTICES);
        result = result.and(cleanup);
    }
    if d.context {
        let cleanup = d.send(0x201, wire::CONTEXT, &[], 0x1100, 24);
        result = result.and(cleanup);
    }
    if let Err(error) = result {
        d.fail(error);
    }
    let restored = d.restore_cpu();
    result = result.and(restored);
    d.owner = 0;
    d.context = false;
    d.vertices = false;
    d.output = Texture::default();
    d.textures.fill(Texture::default());
    d.bytes = 0;
    crate::log!(
        "gpu: compositor released pid={} cleanup={}\n",
        pid,
        result.err().unwrap_or(0)
    );
    result
}

pub fn retire(pid: u64) {
    if unsafe { DEVICE.as_ref().is_some_and(|d| d.owner == pid && pid != 0) } {
        if let Err(error) = close(pid) {
            crate::log!("gpu: retiring compositor error={}\n", error);
        }
    }
}
