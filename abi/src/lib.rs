#![no_std]

#[cfg(test)]
extern crate std;
mod vector;
pub use vector::*;
mod terminal;
pub use terminal::*;
mod display;
pub use display::*;
pub mod graphics;
pub use graphics::*;
mod usb;
pub use usb::*;
mod capture;
pub use capture::*;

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
pub const SOCKET: u64 = 20;
pub const SOCKET_BIND: u64 = 21;
pub const SOCKET_CONNECT: u64 = 22;
pub const SOCKET_SEND: u64 = 23;
pub const SOCKET_RECV: u64 = 24;
pub const SOCKET_CLOSE: u64 = 25;
pub const FD_OPEN: u64 = 26;
pub const FD_READ: u64 = 27;
pub const FD_WRITE: u64 = 28;
pub const FD_CLOSE: u64 = 29;
pub const FD_DUP2: u64 = 30;
pub const FD_PIPE: u64 = 31;
pub const SPAWN_IO: u64 = 32;
pub const FD_SEEK: u64 = 33;
pub const FD_CONSOLE: u64 = 34;
pub const FD_TRUNCATE: u64 = 232;
pub const FD_SYNC: u64 = 233;
pub const SELF_PID: u64 = 234;
pub const VM_RESERVE: u64 = 235;
pub const VM_UNMAP: u64 = 236;
pub const VM_PROTECT: u64 = 237;
pub const VM_LIMIT: u64 = 238;
pub const VM_GET_LIMIT: u64 = 239;
pub const VM_READ: u64 = 1;
pub const VM_WRITE: u64 = 2;
pub const VM_EXEC: u64 = 4;
pub const SLEEP_MS: u64 = 48;
pub const THREAD_CREATE: u64 = 49;
pub const THREAD_EXIT: u64 = 50;
pub const THREAD_JOIN: u64 = 51;
pub const TASK_ID: u64 = 52;
pub const FUTEX_WAIT: u64 = 53;
pub const FUTEX_WAKE: u64 = 54;
pub const NO_TASK: i64 = -40;
pub const DEADLOCK: i64 = -41;
pub const BUSY: i64 = -42;
pub const MAX_SLEEP_MS: u64 = 60_000;
pub const UNIX_TIME: u64 = 64;
pub const RANDOM_BYTES: u64 = 65;
pub const MONOTONIC_MS: u64 = 66;
pub const CPU_INFO: u64 = 67;
pub const CPU_CURRENT: u64 = 68;
pub const SOCKET_LISTEN: u64 = 96;
pub const SOCKET_ACCEPT: u64 = 97;
pub const SOCKET_LOCAL: u64 = 98;
pub const NETWORK_CONFIG: u64 = 208;
pub const NETWORK_LEASE: u64 = 209;
pub const SOCKET_DIAGNOSTICS: u64 = 210;
pub const NETWORK_STATIC: u64 = 0;
pub const NETWORK_DHCP: u64 = 1;
pub const NETWORK_RENEW: u64 = 2;
pub const LEASE_STATIC: u64 = 0;
pub const LEASE_BOUND: u64 = 1;
pub const LEASE_EXPIRED: u64 = 2;
pub const DHCP_NAK: i64 = -211;
pub const NETWORK_FULL: i64 = -212;

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct NetworkConfig {
    pub mode: u64,
    pub timeout_ms: u64,
    pub address: [u8; 4],
    pub netmask: [u8; 4],
    pub gateway: [u8; 4],
    pub dns: [u8; 4],
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct NetworkLease {
    pub state: u64,
    pub expires_ms: u64,
    pub renew_ms: u64,
    pub rebind_ms: u64,
    pub server: [u8; 4],
    pub reserved: [u8; 4],
    pub error: i64,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct SocketDiagnostic {
    pub owner: u64,
    pub handle: u64,
    pub kind: u64,
    pub local: SocketAddress,
    pub peer: SocketAddress,
    // 0 unconnected, 1 connecting, 2 connected, 3 listening, 4 closing, 5 error.
    pub state: u64,
    pub received_bytes: u64,
    pub queued_datagrams: u64,
    pub unacknowledged_bytes: u64,
    pub error: i64,
}

pub const MAX_BACKLOG: usize = 8;
pub const NO_SOCKETS: i64 = -100;
pub const NOT_LISTENING: i64 = -101;

pub const OPEN_READ: u64 = 1;
pub const OPEN_WRITE: u64 = 2;
pub const OPEN_CREATE: u64 = 4;
pub const OPEN_TRUNCATE: u64 = 8;
pub const OPEN_APPEND: u64 = 16;
pub const OPEN_EXCLUSIVE: u64 = 32;
pub const OPEN_MODE: u64 = 64;
pub const OPEN_DIRECTORY: u64 = 128;
pub const MAX_FDS: usize = 16;
pub const PIPE_CAPACITY: usize = 1024;
pub const BAD_FD: i64 = -24;
pub const BROKEN_PIPE: i64 = -25;
pub const NO_FDS: i64 = -26;
pub const STORAGE_INFO: u64 = 80;
pub const STORAGE_FLUSH: u64 = 81;
pub const BLOCK_CACHE_INFO: u64 = 82;

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct BlockCacheInfo {
    pub enabled: u64,
    pub capacity_bytes: u64,
    pub resident_bytes: u64,
    pub entries: u64,
    pub hits: u64,
    pub misses: u64,
    pub evictions: u64,
    pub invalidations: u64,
    pub device_reads: u64,
    pub device_writes: u64,
    pub device_flushes: u64,
}
pub const FILE_LIMIT: u64 = 112;
pub const FD_LOCK: u64 = 113;
pub const LOCK_UNLOCK: u64 = 0;
pub const LOCK_EXCLUSIVE: u64 = 1;
pub const IDENTITY: u64 = 128;
pub const SET_IDENTITY: u64 = 129;
pub const STAT: u64 = 130;
pub const FSTAT: u64 = 131;
pub const CHMOD: u64 = 132;
pub const CHOWN: u64 = 133;
pub const GROUP_CREATE: u64 = 134;
pub const GROUP_REMOVE: u64 = 135;
pub const GROUP_LIMIT: u64 = 136;
pub const GROUP_ATTACH: u64 = 137;
pub const GROUP_INFO: u64 = 138;
pub const UNLINK: u64 = 144;
pub const RENAME: u64 = 145;
pub const RENAME_NO_REPLACE: u64 = 272;
pub const CHDIR: u64 = 146;
pub const GETCWD: u64 = 147;
pub const GET_ARGV: u64 = 148;
pub const GET_ENV: u64 = 149;
pub const ENV_SET: u64 = 150;
pub const ENV_UNSET: u64 = 151;
pub const SPAWN_VECTOR: u64 = 152;
// Explicit Linux x86_64 static ELF launch; takes the same SpawnVector record.
pub const LINUX_SPAWN: u64 = 306;
pub const SPAWN_PROFILE_VECTOR: u64 = 154;
pub const NATIVE_PROFILE_LIGHT: u64 = 0;
pub const NATIVE_PROFILE_LARGE: u64 = 1;
pub const JAIL_ENTER: u64 = 160;
pub const JAIL_INFO: u64 = 161;
pub const DEVICE_IRQ_INFO: u64 = 211;

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct DeviceIrqInfo {
    // A zero line means the device is absent/unavailable, never an ISA IRQ 0 route.
    pub network_line: u64,
    pub disk_line: u64,
    pub network_irqs: u64,
    pub disk_irqs: u64,
    pub spurious: u64,
    pub halt_wakes: u64,
    pub early_polls: u64,
    pub network_status: u64,
    pub disk_status: u64,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct JailInfo {
    // Zero outside a jail; otherwise the entering process's immutable PID.
    pub handle: u64,
    pub network: u64,
}
pub const NOT_EMPTY: i64 = -144;
pub const CROSS_DEVICE: i64 = -145;
pub const PERMISSION: i64 = -140;
pub const QUOTA: i64 = -141;
pub const NO_GROUP: i64 = -142;
pub const GROUP_FULL: i64 = -143;
pub const GROUP_PERIOD_MS: u64 = 100;
pub const PROCESS_KILL: u64 = 192;
pub const RUNTIME_PROCESS_INFO: u64 = 193;
pub const RUNTIME_CPU_INFO: u64 = 194;
pub const RUNTIME_MEMORY_INFO: u64 = 195;
pub const SCHEDULER_INFO: u64 = 312;
pub const TASK_SCHEDULING: u64 = 313;
pub const SCHEDULING_NORMAL: u64 = 0;
pub const SCHEDULING_INTERACTIVE: u64 = 1;
pub const SCHEDULING_BACKGROUND: u64 = 2;
pub const WAIT_POLL: u64 = 196;
pub const CONSOLE_OWNER: u64 = 197;
pub const TERMINAL_MODE: u64 = 198;
pub const TERMINAL_POLL: u64 = 199;
pub const TERMINAL_INFO: u64 = 200;
pub const TERMINAL_READ: u64 = 201;
pub const TERMINAL_RAW: u64 = 0;
pub const TERMINAL_COOKED: u64 = 1;
pub const GRAPHICAL_CONSOLE_OPEN: u64 = 255;
pub const GRAPHICAL_CONSOLE_INPUT: u64 = 256;
pub const GRAPHICAL_CONSOLE_OUTPUT: u64 = 257;
pub const GRAPHICAL_CONSOLE_CLOSE: u64 = 258;
pub const AUDIO_OPEN: u64 = 267;
pub const AUDIO_WRITE: u64 = 268;
pub const AUDIO_STATUS: u64 = 269;
pub const AUDIO_CONTROL: u64 = 270;
pub const AUDIO_CLOSE: u64 = 271;
pub const AUDIO_PLAY: u64 = 1;
pub const AUDIO_PAUSE: u64 = 2;
pub const AUDIO_FLUSH: u64 = 3;
pub const AUDIO_DRAIN: u64 = 4;
pub const AUDIO_VOLUME: u64 = 5;
pub const AUDIO_MASTER_SET: u64 = 6;
pub const AUDIO_MASTER_GET: u64 = 7;
pub const AUDIO_PAUSED: u64 = 1;
pub const AUDIO_RUNNING: u64 = 2;
pub const AUDIO_DRAINED: u64 = 4;
pub const AUDIO_FAILED: u64 = 8;
pub const AUDIO_MAX_SAMPLES: usize = 2048;
pub const FD_FLAGS: u64 = 280;
pub const FD_POLL: u64 = 281;
pub const FD_COUNT: u64 = 295;
pub const FD_NONBLOCK: u64 = 1;
pub const POLL_READ: u64 = 1;
pub const POLL_WRITE: u64 = 2;
pub const POLL_HUP: u64 = 4;
pub const POLL_ERROR: u64 = 8;
pub const POLL_INVALID: u64 = 16;
pub const THREAD_DETACH: u64 = 296;
pub const GET_ENV_EXT: u64 = 297;
pub const ENV_UPDATE_EXT: u64 = 298;

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct PollFd {
    pub fd: i64,
    pub events: u64,
    pub revents: u64,
}

/// Fixed 48-kHz stereo signed-16 PCM; frames count stereo pairs since open/flush.
#[derive(Clone, Copy, Default, Debug)]
#[repr(C)]
pub struct AudioStatus {
    pub rate: u64,
    pub played_frames: u64,
    pub queued_frames: u64,
    pub underruns: u64,
    pub flags: u64,
    pub error: i64,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct TerminalInfo {
    pub mode: u64,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct RuntimeProcessInfo {
    pub pid: u64,
    pub parent: u64,
    pub uid: u64,
    pub state: u64,
    pub user_us: u64,
    pub kernel_us: u64,
    pub owned_frames: u64,
    pub io_wait_us: u64,
    pub io_completed: u64,
    pub io_latency_us: u64,
    pub io_max_us: u64,
    pub name: [u8; 32],
}

pub const PROCESS_SNAPSHOT_INDEX: u64 = 1;
pub const PROCESS_SNAPSHOT_PID: u64 = 2;
pub const PROCESS_BOOT_INFO: u64 = 3;

#[derive(Clone, Copy)]
#[repr(C)]
pub struct ProcessSnapshot {
    pub pid: u64,
    pub parent: u64,
    pub uid: u64,
    pub gid: u64,
    pub birth_ms: u64,
    pub observed_ms: u64,
    pub cwd_len: u64,
    pub name: [u8; 32],
    pub argv: ArgVector,
    pub environment: EnvVectorExt,
    pub cwd: [u8; MAX_PATH],
}

impl Default for ProcessSnapshot {
    fn default() -> Self {
        Self {
            pid: 0,
            parent: 0,
            uid: 0,
            gid: 0,
            birth_ms: 0,
            observed_ms: 0,
            cwd_len: 0,
            name: [0; 32],
            argv: ArgVector::EMPTY,
            environment: EnvVectorExt::EMPTY,
            cwd: [0; MAX_PATH],
        }
    }
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct KernelBootInfo {
    pub monotonic_ms: u64,
    pub id: [u8; 16],
}

#[cfg(test)]
mod process_snapshot_tests {
    use super::*;
    use core::mem::{align_of, offset_of, size_of};

    #[test]
    fn process_observation_wire_layout_preserves_legacy_record() {
        assert_eq!(size_of::<RuntimeProcessInfo>(), 120);
        assert_eq!(size_of::<ProcessSnapshot>(), 3832);
        assert_eq!(align_of::<ProcessSnapshot>(), 8);
        assert_eq!(offset_of!(ProcessSnapshot, name), 56);
        assert_eq!(offset_of!(ProcessSnapshot, argv), 88);
        assert_eq!(offset_of!(ProcessSnapshot, environment), 616);
        assert_eq!(offset_of!(ProcessSnapshot, cwd), 3704);
        assert_eq!(size_of::<KernelBootInfo>(), 24);
        assert_eq!(offset_of!(KernelBootInfo, id), 8);
        assert_eq!(size_of::<SchedulerInfo>(), 104);
        assert_eq!(size_of::<TaskSchedulingInfo>(), 72);
        assert_eq!(size_of::<DisplayBlock>(), 48);
        assert_eq!(size_of::<GpuUploadBlock>(), 56);
        assert_eq!(size_of::<DesktopWait>(), 48);
    }
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct RuntimeCpuInfo {
    pub logical_id: u64,
    pub user_us: u64,
    pub kernel_us: u64,
    pub sample_us: u64,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct SchedulerInfo {
    pub logical_id: u64,
    pub sample_us: u64,
    pub gate_acquisitions: u64,
    pub gate_wait_us: u64,
    pub gate_wait_max_us: u64,
    pub gate_hold_us: u64,
    pub gate_hold_max_us: u64,
    pub services: u64,
    pub runnable_wait_us: u64,
    pub runnable_wait_max_us: u64,
    pub interactive_services: u64,
    pub interactive_wait_us: u64,
    pub interactive_wait_max_us: u64,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct TaskSchedulingInfo {
    pub tid: u64,
    pub class: u64,
    pub services: u64,
    pub runnable_wait_us: u64,
    pub runnable_wait_max_us: u64,
    pub syscalls: u64,
    pub syscall_latency_us: u64,
    pub syscall_latency_max_us: u64,
    pub head_of_line_us: u64,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct RuntimeMemoryInfo {
    pub total_frames: u64,
    pub free_frames: u64,
    pub process_owned_frames: u64,
    pub live_processes: u64,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct CpuInfo {
    pub logical_id: u64,
    pub lapic_id: u64,
    pub online: u64,
    pub entries: u64,
    pub timers: u64,
    pub ipis: u64,
    pub dispatches: u64,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
#[repr(C)]
pub struct Identity {
    pub uid: u32,
    pub gid: u32,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct FileStat {
    pub node: u64,
    pub size: u64,
    pub kind: u64,
    pub uid: u32,
    pub gid: u32,
    pub mode: u64,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct GroupLimits {
    pub pages: u64,
    pub tasks: u64,
    pub cpu_ms: u64,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct GroupInfo {
    pub handle: u64,
    pub parent: u64,
    pub pages: u64,
    pub tasks: u64,
    pub processes: u64,
    pub cpu_total_ms: u64,
    pub cpu_period_ms: u64,
    pub limits: GroupLimits,
}

pub const UDP: u64 = 1;
pub const TCP: u64 = 2;
pub const SOCKET_BUFFER: usize = 4096;
pub const MAX_DATAGRAM: usize = 1472;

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
pub const BAD_SOCKET: i64 = -16;
pub const ADDRESS_IN_USE: i64 = -17;
pub const NOT_CONNECTED: i64 = -18;
pub const CONNECTION_REFUSED: i64 = -19;
pub const CONNECTION_RESET: i64 = -20;
pub const DNS_ERROR: i64 = -21;
pub const DNS_NOT_FOUND: i64 = -22;
pub const UNAVAILABLE: i64 = -23;
pub const DISK_MISSING: i64 = -80;
pub const DISK_IO: i64 = -81;
pub const FS_CORRUPT: i64 = -82;
pub const FS_VERSION: i64 = -83;
pub const DISK_FULL: i64 = -84;
pub const FS_UNMOUNTED: i64 = -85;

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct StorageInfo {
    pub sectors: u64,
    pub mounted: u64,
    pub readonly: u64,
    pub used_nodes: u64,
    pub total_nodes: u64,
    pub file_capacity: u64,
    pub generation: u64,
    pub error: i64,
}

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
    pub dns: [u8; 4],
    pub received: u64,
    pub transmitted: u64,
    pub dropped: u64,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct ArpEntry {
    pub address: [u8; 4],
    pub mac: [u8; 6],
    // Read results use reserved[0] = ARP_PERMANENT for fixed neighbors.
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

pub const TRACE_PROBE: u64 = 320;
pub const SOCKET_SHUTDOWN_WRITE: u64 = 321;
pub const LINK_SET: u64 = 322;
pub const ROUTE_INFO: u64 = 323;
pub const ROUTE_CHANGE: u64 = 324;
pub const ROUTE_LOOKUP: u64 = 325;
pub const NEIGHBOR_CHANGE: u64 = 326;
pub const ADDRESS_CLEAR: u64 = 327;
pub const LINK_INFO: u64 = 328;
pub const NETWORK_ADD: u64 = 0;
pub const NETWORK_REPLACE: u64 = 1;
pub const NETWORK_DELETE: u64 = 2;
pub const NETWORK_FLUSH: u64 = 3;
pub const ROUTE_CONNECTED: u64 = 1;
pub const ARP_PERMANENT: u8 = 1;

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct RouteEntry {
    pub destination: [u8; 4],
    pub gateway: [u8; 4],
    pub prefix: u64,
    pub metric: u64,
    pub flags: u64,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct TraceReply {
    pub reply: PingReply,
    pub kind: u64,
    pub code: u64,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
#[repr(C)]
pub struct SocketAddress {
    pub address: [u8; 4],
    pub port: u16,
    pub reserved: [u8; 2],
}

impl SocketAddress {
    pub const fn new(address: [u8; 4], port: u16) -> Self {
        Self {
            address,
            port,
            reserved: [0; 2],
        }
    }
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct SocketIo {
    pub peer: SocketAddress,
    pub buffer: u64,
    pub length: u64,
    pub timeout_ms: u64,
}
