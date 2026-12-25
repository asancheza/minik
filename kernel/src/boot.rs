use core::cell::UnsafeCell;
use core::ptr;

#[repr(C)]
struct Request<T> {
    id: [u64; 4],
    revision: u64,
    response: UnsafeCell<*const T>,
}

// Limine publishes responses before entering the BSP.
unsafe impl<T> Sync for Request<T> {}

const MAGIC: [u64; 2] = [0xc7b1dd30df4c8b88, 0x0a82e883a194f07b];

#[used]
#[link_section = ".limine_requests_start"]
static START: [u64; 4] = [
    0xf6b8f4b39de7d1ae,
    0xfab91a6940fcb9cf,
    0x785c6ed015d3e316,
    0x181e920a7852b9d9,
];

#[used]
#[link_section = ".limine_requests"]
static mut BASE: [u64; 3] = [0xf9562b2d5c95a6c8, 0x6a7b384944536bdc, 3];

#[repr(C)]
pub struct MemoryEntry {
    pub base: u64,
    pub length: u64,
    pub kind: u64,
}

#[repr(C)]
pub struct MemoryMap {
    pub revision: u64,
    pub count: u64,
    pub entries: *const *const MemoryEntry,
}

#[repr(C)]
struct DirectMap {
    revision: u64,
    offset: u64,
}

#[repr(C)]
struct Rsdp {
    revision: u64,
    address: u64,
}

#[used]
#[link_section = ".limine_requests"]
static RSDP: Request<Rsdp> = Request {
    id: [MAGIC[0], MAGIC[1], 0xc5e77b6b397e7b43, 0x27637845accdcf3c],
    revision: 0,
    response: UnsafeCell::new(ptr::null()),
};

pub fn rsdp() -> Option<u64> {
    let response = unsafe { ptr::read_volatile(RSDP.response.get()) };
    if response.is_null() {
        None
    } else {
        Some(unsafe { (*response).address })
    }
}

#[used]
#[link_section = ".limine_requests"]
static MEMORY: Request<MemoryMap> = Request {
    id: [MAGIC[0], MAGIC[1], 0x67cf3d9d378a806f, 0xe304acdfc50c3c62],
    revision: 0,
    response: UnsafeCell::new(ptr::null()),
};

#[used]
#[link_section = ".limine_requests"]
static DIRECT: Request<DirectMap> = Request {
    id: [MAGIC[0], MAGIC[1], 0x48dcf1cb8ad2b852, 0x63984e959a98244b],
    revision: 0,
    response: UnsafeCell::new(ptr::null()),
};

#[repr(C)]
pub struct Framebuffer {
    pub address: u64,
    pub width: u64,
    pub height: u64,
    pub pitch: u64,
    pub bpp: u16,
    pub model: u8,
    pub red_size: u8,
    pub red_shift: u8,
    pub green_size: u8,
    pub green_shift: u8,
    pub blue_size: u8,
    pub blue_shift: u8,
    pub reserved: [u8; 7],
    pub edid_size: u64,
    pub edid: u64,
}

#[repr(C)]
struct Framebuffers {
    revision: u64,
    count: u64,
    buffers: *const *const Framebuffer,
}

#[used]
#[link_section = ".limine_requests"]
static FRAMEBUFFER: Request<Framebuffers> = Request {
    id: [MAGIC[0], MAGIC[1], 0x9d5827dcd881dd75, 0xa3148604f6fab11b],
    revision: 0,
    response: UnsafeCell::new(ptr::null()),
};

pub fn framebuffer() -> Option<&'static Framebuffer> {
    unsafe {
        let response = ptr::read_volatile(FRAMEBUFFER.response.get());
        if response.is_null() || (*response).count == 0 || (*response).buffers.is_null() {
            return None;
        }
        (*(*response).buffers).as_ref()
    }
}

#[repr(C)]
pub struct Cpu {
    pub processor_id: u32,
    pub lapic_id: u32,
    reserved: u64,
    pub goto_address: core::sync::atomic::AtomicU64,
    pub extra_argument: u64,
}

#[repr(C)]
pub struct Multiprocessors {
    pub revision: u64,
    pub flags: u32,
    pub bsp_lapic_id: u32,
    pub count: u64,
    pub cpus: *const *mut Cpu,
}

#[repr(C)]
struct SmpRequest {
    header: Request<Multiprocessors>,
    flags: u64,
}

#[used]
#[link_section = ".limine_requests"]
static SMP: SmpRequest = SmpRequest {
    header: Request {
        id: [MAGIC[0], MAGIC[1], 0x95a67b819a1b857e, 0xa0b61b723b6a73e0],
        revision: 0,
        response: UnsafeCell::new(ptr::null()),
    },
    // Use xAPIC; do not silently truncate x2APIC IDs.
    flags: 0,
};

pub fn multiprocessors() -> &'static Multiprocessors {
    let response = unsafe { ptr::read_volatile(SMP.header.response.get()) };
    assert!(!response.is_null(), "missing Limine SMP response");
    unsafe { &*response }
}

#[used]
#[link_section = ".limine_requests_end"]
static END: [u64; 2] = [0xadc0e0531bb10d03, 0x9572709f31764c62];

pub fn responses() -> (&'static MemoryMap, u64) {
    unsafe {
        assert_eq!(
            ptr::read_volatile(ptr::addr_of!(BASE[2])),
            0,
            "unsupported Limine revision"
        );
        let memory = ptr::read_volatile(MEMORY.response.get());
        let direct = ptr::read_volatile(DIRECT.response.get());
        assert!(
            !memory.is_null() && !direct.is_null(),
            "missing boot responses"
        );
        (&*memory, (*direct).offset)
    }
}
