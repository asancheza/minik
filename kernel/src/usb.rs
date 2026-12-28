//! QEMU-only boot enumeration. No DMA or controller work survives user startup.
use crate::{
    clock,
    io::{inl, outl, outw},
    memory, usb_descriptor as descriptor,
};
use core::{
    ptr,
    sync::atomic::{fence, Ordering},
};
use minik_abi::*;

const QEMU_XHCI: u32 = 0x000d_1b36;
const BAR_SIZE: u64 = 0x4000;
const DMA_PAGES: usize = 8;
const TIMEOUT: u64 = 1000;
const DCBAA: usize = 0;
const COMMAND: usize = 1;
const EVENT: usize = 2;
const ERST: usize = 3;
const INPUT: usize = 4;
const OUTPUT: usize = 5;
const TRANSFER: usize = 6;
const DATA: usize = 7;

#[derive(Clone, Copy, Default)]
#[repr(C)]
struct Trb {
    parameter: u64,
    status: u32,
    control: u32,
}

struct Controller {
    base: *mut u8,
    operation: usize,
    runtime: usize,
    doorbell: usize,
    slot: u8,
    function: u8,
    pci_command: u16,
    pages: [u64; DMA_PAGES],
    command: usize,
    transfer: usize,
    event: usize,
    cycle: u32,
    events: u64,
    completion: u8,
}

static mut INFO: Option<UsbControllerInfo> = None;
static mut DEVICES: [UsbDeviceInfo; USB_MAX_DEVICES] = [const {
    UsbDeviceInfo {
        port: 0,
        speed: 0,
        vendor: 0,
        product: 0,
        version: 0,
        device_class: 0,
        device_subclass: 0,
        device_protocol: 0,
        configuration: 0,
        interfaces: 0,
        interface_class: 0,
        interface_subclass: 0,
        interface_protocol: 0,
        endpoints: 0,
        completion: 0,
        error: 0,
    }
}; USB_MAX_DEVICES];
static mut ERROR: i64 = UNAVAILABLE;

unsafe fn pci(slot: u8, function: u8, register: u8) -> u32 {
    outl(
        0xcf8,
        0x8000_0000 | u32::from(slot) << 11 | u32::from(function) << 8 | u32::from(register & 0xfc),
    );
    inl(0xcfc)
}

impl Controller {
    unsafe fn read(&self, offset: usize) -> u32 {
        self.base.add(offset).cast::<u32>().read_volatile()
    }
    unsafe fn write(&self, offset: usize, value: u32) {
        self.base.add(offset).cast::<u32>().write_volatile(value);
    }
    unsafe fn write64(&self, offset: usize, value: u64) {
        self.write(offset, value as u32);
        self.write(offset + 4, (value >> 32) as u32);
    }
    unsafe fn wait(&self, offset: usize, mask: u32, value: u32) -> Result<(), i64> {
        let start = clock::millis();
        while self.read(offset) & mask != value {
            if clock::millis().saturating_sub(start) >= TIMEOUT {
                return Err(TIMED_OUT);
            }
            core::hint::spin_loop();
        }
        Ok(())
    }
    unsafe fn reset(&self) -> Result<(), i64> {
        self.write(self.operation, 0);
        self.wait(self.operation + 4, 1, 1)?;
        self.write(self.operation, 2);
        self.wait(self.operation, 2, 0)?;
        self.wait(self.operation + 4, 1 << 11, 0)
    }
    unsafe fn start(&mut self) -> Result<(), i64> {
        for page in &mut self.pages {
            *page = memory::allocate_dma_pages(1)?;
        }
        let table = memory::direct(self.pages[ERST]).cast::<u64>();
        table.write_volatile(self.pages[EVENT]);
        table.add(1).write_volatile(256);
        self.write64(self.operation + 0x30, self.pages[DCBAA]);
        self.write64(self.operation + 0x18, self.pages[COMMAND] | 1);
        self.write(self.operation + 0x38, 1);
        self.write(self.runtime + 0x20, 0);
        self.write(self.runtime + 0x24, 0);
        self.write(self.runtime + 0x28, 1);
        self.write64(self.runtime + 0x30, self.pages[ERST]);
        self.write64(self.runtime + 0x38, self.pages[EVENT]);
        fence(Ordering::SeqCst);
        self.write(self.operation, 1);
        self.wait(self.operation + 4, 1, 0)
    }
    unsafe fn release(&self) -> Result<(), i64> {
        // A failed halt/reset may still own DMA; never recycle those frames.
        self.reset()?;
        self.write64(self.operation + 0x30, 0);
        self.write64(self.operation + 0x18, 0);
        self.write(self.runtime + 0x28, 0);
        self.write64(self.runtime + 0x30, 0);
        self.write64(self.runtime + 0x38, 0);
        pci(self.slot, self.function, 4);
        outw(0xcfc, self.pci_command & !4);
        if pci(self.slot, self.function, 4) & 4 != 0 {
            return Err(UNAVAILABLE);
        }
        for &page in &self.pages {
            if page != 0 {
                memory::release_dma_pages(page, 1);
            }
        }
        Ok(())
    }
    unsafe fn enqueue(&mut self, trb: Trb, command: bool) -> Result<u64, i64> {
        let (page, index) = if command {
            (self.pages[COMMAND], &mut self.command)
        } else {
            (self.pages[TRANSFER], &mut self.transfer)
        };
        // Boot work is bounded below one producer-ring traversal.
        if *index >= 255 {
            return Err(TOO_LARGE);
        }
        let address = page + (*index * 16) as u64;
        memory::direct(address).cast::<Trb>().write_volatile(Trb {
            control: trb.control | 1,
            ..trb
        });
        *index += 1;
        Ok(address)
    }
    unsafe fn completion(&mut self, kind: u32, address: u64, slot: u8) -> Result<Trb, i64> {
        let start = clock::millis();
        loop {
            if clock::millis().saturating_sub(start) >= TIMEOUT {
                return Err(TIMED_OUT);
            }
            if self.read(self.operation + 4) & ((1 << 2) | (1 << 12)) != 0 {
                return Err(USB_TRANSFER_ERROR);
            }
            let event = memory::direct(self.pages[EVENT] + (self.event * 16) as u64).cast::<Trb>();
            let control = ptr::addr_of!((*event).control).read_volatile();
            if control & 1 == self.cycle {
                fence(Ordering::Acquire);
                let event = event.read_volatile();
                self.event += 1;
                if self.event == 256 {
                    self.event = 0;
                    self.cycle ^= 1;
                }
                self.events += 1;
                self.write64(
                    self.runtime + 0x38,
                    self.pages[EVENT] + (self.event * 16) as u64 | 8,
                );
                let event_kind = (event.control >> 10) & 63;
                if event_kind == 34 {
                    continue;
                }
                self.completion = (event.status >> 24) as u8;
                if event_kind != kind
                    || slot != 0 && event.control >> 24 != u32::from(slot)
                    || kind == 32 && (event.control >> 16) & 31 != 1
                {
                    return Err(USB_TRANSFER_ERROR);
                }
                if event.parameter != address {
                    // Descriptor reads require the complete requested bytes.
                    return Err(USB_TRANSFER_ERROR);
                }
                if self.completion != 1 {
                    return Err(USB_TRANSFER_ERROR);
                }
                return Ok(event);
            }
            core::hint::spin_loop();
        }
    }
    unsafe fn command(&mut self, kind: u32, slot: u8, parameter: u64) -> Result<Trb, i64> {
        let address = self.enqueue(
            Trb {
                parameter,
                status: 0,
                control: kind << 10 | u32::from(slot) << 24,
            },
            true,
        )?;
        fence(Ordering::SeqCst);
        self.write(self.doorbell, 0);
        self.completion(33, address, slot)
    }
    unsafe fn context(&self, offset: usize, value: u32) {
        memory::direct(self.pages[INPUT] + offset as u64)
            .cast::<u32>()
            .write_volatile(value);
    }
    unsafe fn endpoint(&self, packet: u16) {
        self.context(64 + 4, 3 << 1 | 4 << 3 | u32::from(packet) << 16);
        self.context(64 + 8, self.pages[TRANSFER] as u32 | 1);
        self.context(64 + 12, (self.pages[TRANSFER] >> 32) as u32);
        self.context(64 + 16, 8);
    }
    unsafe fn get_descriptor(&mut self, slot: u8, kind: u8, length: usize) -> Result<&[u8], i64> {
        if length == 0 || length > 4096 {
            return Err(TOO_LARGE);
        }
        ptr::write_bytes(memory::direct(self.pages[DATA]), 0, 4096);
        let setup = u64::from_le_bytes([0x80, 6, 0, kind, 0, 0, length as u8, (length >> 8) as u8]);
        self.enqueue(
            Trb {
                parameter: setup,
                status: 8,
                control: 2 << 10 | 1 << 6 | 3 << 16,
            },
            false,
        )?;
        self.enqueue(
            Trb {
                parameter: self.pages[DATA],
                status: length as u32,
                control: 3 << 10 | 1 << 16 | 1 << 2,
            },
            false,
        )?;
        let status = self.enqueue(
            Trb {
                parameter: 0,
                status: 0,
                control: 4 << 10 | 1 << 5,
            },
            false,
        )?;
        fence(Ordering::SeqCst);
        self.write(self.doorbell + usize::from(slot) * 4, 1);
        let event = self.completion(32, status, slot)?;
        if event.status & 0xffffff != 0 {
            return Err(USB_TRANSFER_ERROR);
        }
        fence(Ordering::Acquire);
        Ok(core::slice::from_raw_parts(
            memory::direct(self.pages[DATA]),
            length,
        ))
    }
    unsafe fn enumerate(&mut self, port: usize, info: &mut UsbDeviceInfo) -> Result<(), i64> {
        let register = self.operation + 0x400 + (port - 1) * 16;
        let state = self.read(register);
        let speed = ((state >> 10) & 15) as u8;
        if !(1..=4).contains(&speed) {
            return Err(UNAVAILABLE);
        }
        if speed != 4 {
            self.write(register, (state & (1 << 9)) | 1 << 4);
            self.wait(register, 1 << 4, 0)?;
        }
        let state = self.read(register);
        if state & 3 != 3 {
            return Err(UNAVAILABLE);
        }
        let speed = ((state >> 10) & 15) as u8;
        info.speed = u64::from(speed);
        let enabled = self.command(9, 0, 0)?;
        let slot = (enabled.control >> 24) as u8;
        if slot != 1 {
            return Err(USB_TRANSFER_ERROR);
        }
        ptr::write_bytes(memory::direct(self.pages[INPUT]), 0, 4096);
        ptr::write_bytes(memory::direct(self.pages[OUTPUT]), 0, 4096);
        ptr::write_bytes(memory::direct(self.pages[TRANSFER]), 0, 4096);
        self.transfer = 0;
        memory::direct(self.pages[DCBAA] + 8)
            .cast::<u64>()
            .write_volatile(self.pages[OUTPUT]);
        self.context(4, 3);
        self.context(32, u32::from(speed) << 20 | 1 << 27);
        self.context(36, (port as u32) << 16);
        let initial_packet = match speed {
            3 => 64,
            4 => 512,
            _ => 8,
        };
        self.endpoint(initial_packet);
        let result = self.read_device(slot, speed, initial_packet, info);
        let completion = self.completion;
        let disabled = self.command(10, slot, 0);
        if let Err(error) = disabled {
            return Err(error);
        }
        self.completion = completion;
        result
    }
    unsafe fn read_device(
        &mut self,
        slot: u8,
        speed: u8,
        packet: u16,
        info: &mut UsbDeviceInfo,
    ) -> Result<(), i64> {
        self.command(11, slot, self.pages[INPUT])?;
        let first = self.get_descriptor(slot, 1, 8)?;
        if first[0] != 18 || first[1] != 1 {
            return Err(INVALID);
        }
        let actual_packet = descriptor::packet_size(first[7], speed).ok_or(INVALID)?;
        if actual_packet != packet {
            self.context(4, 2);
            self.endpoint(actual_packet);
            self.command(13, slot, self.pages[INPUT])?;
        }
        let parsed = descriptor::device(self.get_descriptor(slot, 1, 18)?, speed).ok_or(INVALID)?;
        info.vendor = u64::from(parsed.vendor);
        info.product = u64::from(parsed.product);
        info.version = u64::from(parsed.version);
        info.device_class = u64::from(parsed.class);
        info.device_subclass = u64::from(parsed.subclass);
        info.device_protocol = u64::from(parsed.protocol);
        let length =
            descriptor::configuration_length(self.get_descriptor(slot, 2, 9)?).ok_or(TOO_LARGE)?;
        let config =
            descriptor::configuration(self.get_descriptor(slot, 2, length)?).ok_or(INVALID)?;
        info.configuration = u64::from(config.value);
        info.interfaces = u64::from(config.interfaces);
        info.interface_class = u64::from(config.class);
        info.interface_subclass = u64::from(config.subclass);
        info.interface_protocol = u64::from(config.protocol);
        info.endpoints = u64::from(config.endpoints);
        Ok(())
    }
}

pub fn init() {
    match unsafe { initialize() } {
        Ok(info) => unsafe {
            crate::log!(
                "usb: xHCI {:#x}, {} ports, {} root devices; boot snapshot, DMA released\n",
                info.version,
                info.ports,
                info.devices
            );
            INFO = Some(info);
            ERROR = 0;
        },
        Err(error) => unsafe {
            ERROR = error;
            crate::log!(
                "usb: unavailable (error {}); no Wi-Fi/Bluetooth driver\n",
                error
            );
        },
    }
}

unsafe fn initialize() -> Result<UsbControllerInfo, i64> {
    let mut found = None;
    for slot in 0..32 {
        for function in 0..8 {
            if pci(slot, function, 0) == QEMU_XHCI {
                if found.is_some() {
                    return Err(INVALID);
                }
                if pci(slot, function, 8) >> 8 != 0x0c0330 {
                    return Err(INVALID);
                }
                found = Some((slot, function));
            }
        }
    }
    let (slot, function) = found.ok_or(UNAVAILABLE)?;
    let low = pci(slot, function, 0x10);
    if low & 15 != 4 {
        return Err(INVALID);
    }
    let base = u64::from(low & !15) | u64::from(pci(slot, function, 0x14)) << 32;
    let end = base.checked_add(BAR_SIZE).ok_or(INVALID)?;
    // Only the QEMU qemu-xhci 16-KiB BAR contract is supported.
    if base == 0 || base & (BAR_SIZE - 1) != 0 || base < 512 * 1024 * 1024 || end > 1 << 32 {
        return Err(INVALID);
    }
    for page in (base..end).step_by(4096) {
        memory::map_device(page);
    }
    let pci_command = pci(slot, function, 4) as u16;
    outw(0xcfc, (pci_command | 2 | 1 << 10) & !4);
    let mut device = Controller {
        base: memory::direct(base),
        operation: 0,
        runtime: 0,
        doorbell: 0,
        slot,
        function,
        pci_command,
        pages: [0; DMA_PAGES],
        command: 0,
        transfer: 0,
        event: 0,
        cycle: 1,
        events: 0,
        completion: 0,
    };
    if pci(slot, function, 4) as u16 & (6 | 1 << 10) != (2 | 1 << 10) {
        pci(slot, function, 4);
        outw(0xcfc, pci_command & !4);
        return Err(UNAVAILABLE);
    }
    let capabilities = device.read(0);
    let parameters = device.read(4);
    let slots = parameters & 255;
    let ports = (parameters >> 24) as usize;
    let operation = (capabilities & 255) as usize;
    let runtime = (device.read(0x18) & !31) as usize;
    let doorbell = (device.read(0x14) & !3) as usize;
    let structural = device.read(8);
    if operation < 0x20
        || operation & 3 != 0
        || operation + 0x400 + ports * 16 > BAR_SIZE as usize
        || slots == 0
        || ports == 0
        || ports > USB_MAX_DEVICES
        || runtime < 0x800
        || runtime + 0x40 > BAR_SIZE as usize
        || doorbell < 0x800
        || doorbell + 8 > BAR_SIZE as usize
        || !(runtime + 0x40 <= doorbell || doorbell + 8 <= runtime)
        || device.read(0x10) & 4 != 0
        || structural & (0x1f << 27 | 0x1f << 21) != 0
    {
        pci(slot, function, 4);
        outw(0xcfc, pci_command & !4);
        return Err(UNAVAILABLE);
    }
    device.operation = operation;
    device.runtime = runtime;
    device.doorbell = doorbell;
    let free_before = memory::stats().1;
    let result = (|| {
        device.reset()?;
        pci(slot, function, 4);
        outw(0xcfc, pci_command | 6 | 1 << 10);
        if pci(slot, function, 4) as u16 & (6 | 1 << 10) != (6 | 1 << 10) {
            return Err(UNAVAILABLE);
        }
        device.start()?;
        let mut count = 0;
        for port in 1..=ports {
            let state = device.read(operation + 0x400 + (port - 1) * 16);
            if state & 1 == 0 {
                continue;
            }
            let mut info = UsbDeviceInfo {
                port: port as u64,
                ..UsbDeviceInfo::default()
            };
            device.completion = 0;
            if let Err(error) = device.enumerate(port, &mut info) {
                info.error = error;
                info.completion = u64::from(device.completion);
                crate::log!(
                    "usb: port {} enumeration failed error={} completion={}\n",
                    port,
                    error,
                    info.completion
                );
                if error == TIMED_OUT || error == USB_TRANSFER_ERROR {
                    return Err(error);
                }
            }
            DEVICES[count] = info;
            count += 1;
        }
        Ok(UsbControllerInfo {
            version: u64::from(capabilities >> 16),
            ports: ports as u64,
            devices: count as u64,
            events: device.events,
            released_dma_pages: DMA_PAGES as u64,
        })
    })();
    if let Err(error) = device.release() {
        crate::log!(
            "usb: stop failed error={}; {} DMA pages quarantined\n",
            error,
            device.pages.iter().filter(|&&p| p != 0).count()
        );
        return Err(error);
    }
    if memory::stats().1 != free_before {
        crate::log!("usb: DMA accounting mismatch after controller shutdown\n");
        return Err(INVALID);
    }
    result
}

pub fn info() -> Result<UsbControllerInfo, i64> {
    unsafe { INFO.ok_or(ERROR) }
}

pub fn device(index: usize) -> Result<Option<UsbDeviceInfo>, i64> {
    if index >= USB_MAX_DEVICES {
        return Err(INVALID);
    }
    let controller = info()?;
    unsafe { Ok((index < controller.devices as usize).then(|| DEVICES[index])) }
}
