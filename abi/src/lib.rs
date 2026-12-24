#![no_std]

pub const WRITE: u64 = 1;
pub const READ_KEY: u64 = 2;
pub const EXIT: u64 = 3;
pub const SPAWN: u64 = 4;
pub const WAIT: u64 = 5;
pub const YIELD: u64 = 6;
pub const READ_DIR: u64 = 7;
pub const READ_FILE: u64 = 8;
pub const GET_ARGS: u64 = 9;
pub const MEMORY_INFO: u64 = 10;
pub const ALLOC_PAGES: u64 = 11;
pub const CREATE_FILE: u64 = 12;
pub const MAKE_DIR: u64 = 13;
pub const HALT: u64 = 14;
pub const WRITE_FILE: u64 = 15;
pub const PROCESS_INFO: u64 = 16;
pub const NETWORK_INFO: u64 = 17;
pub const ARP_INFO: u64 = 18;
pub const PING: u64 = 19;

pub const INVALID: i64 = -1;
pub const NOT_FOUND: i64 = -2;
pub const NO_MEMORY: i64 = -3;
pub const TOO_LARGE: i64 = -4;
pub const NOT_DIR: i64 = -5;
pub const IS_DIR: i64 = -6;
pub const EXISTS: i64 = -7;
pub const READ_ONLY: i64 = -8;
pub const NO_PROCESS: i64 = -9;
pub const WOULD_BLOCK: i64 = -11;
pub const NETWORK_DOWN: i64 = -12;
pub const TIMED_OUT: i64 = -13;
pub const HOST_UNREACHABLE: i64 = -14;
pub const TTL_EXPIRED: i64 = -15;

pub const MAX_PATH: usize = 128;
pub const MAX_ARGS: usize = 256;
pub const FILE_CAPACITY: usize = 4096;
pub const PAGE_SIZE: usize = 4096;

#[derive(Clone, Copy)]
#[repr(C)]
pub struct DirectoryEntry {
    pub name: [u8; 48],
    pub kind: u64,
    pub size: u64,
}

impl DirectoryEntry {
    pub const EMPTY: Self = Self {
        name: [0; 48],
        kind: 0,
        size: 0,
    };
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct MemoryInfo {
    pub total_pages: u64,
    pub free_pages: u64,
    pub processes: u64,
}

#[derive(Clone, Copy)]
#[repr(C)]
pub struct ProcessInfo {
    pub pid: u64,
    pub parent: u64,
    pub state: u64,
    pub name: [u8; 32],
}

impl ProcessInfo {
    pub const EMPTY: Self = Self {
        pid: 0,
        parent: 0,
        state: 0,
        name: [0; 32],
    };
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct NetworkInfo {
    pub mac: [u8; 6],
    pub reserved: [u8; 2],
    pub address: [u8; 4],
    pub gateway: [u8; 4],
    pub netmask: [u8; 4],
    pub reserved2: [u8; 4],
    pub received: u64,
    pub transmitted: u64,
    pub dropped: u64,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct ArpEntry {
    pub address: [u8; 4],
    pub mac: [u8; 6],
    pub reserved: [u8; 6],
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct PingReply {
    pub address: [u8; 4],
    pub ttl: u8,
    pub reserved: [u8; 3],
    pub sequence: u64,
    pub bytes: u64,
    pub elapsed_ms: u64,
}
