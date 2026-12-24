use core::cell::UnsafeCell;
use core::ptr;

#[repr(C)]
struct Request<T> {
    id: [u64; 4],
    revision: u64,
    response: UnsafeCell<*const T>,
}

// Limine writes responses before entering the single-core kernel.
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
