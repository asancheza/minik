pub const PTY_OPEN: u64 = 273;
pub const PTY_SLAVE: u64 = 274;
pub const TTY_GET: u64 = 275;
pub const TTY_SET: u64 = 276;
pub const TTY_SIZE_GET: u64 = 277;
pub const TTY_SIZE_SET: u64 = 278;
pub const TTY_CONTROL: u64 = 279;
pub const PROCESS_SESSION: u64 = 282;
pub const PROCESS_SIGNAL: u64 = 283;
pub const SIGNAL_MASK: u64 = 284;
pub const SIGNAL_TAKE: u64 = 285;
pub const SPAWN_PTY: u64 = 286;
pub const LOCAL_PAIR: u64 = 287;
pub const LOCAL_LISTEN: u64 = 288;
pub const LOCAL_CONNECT: u64 = 289;
pub const LOCAL_ACCEPT: u64 = 290;
pub const LOCAL_SEND: u64 = 291;
pub const LOCAL_RECV: u64 = 292;
pub const LOCAL_PEER: u64 = 293;
pub const FD_DUP: u64 = 294;
pub const SPAWN_PTY_EXT: u64 = 299;
pub const WAIT_EXT: u64 = 300;
pub const LOCAL_SHUTDOWN: u64 = 301;
pub const SPAWN_GENERIC: u64 = 302;
pub const EXECUTABLE_INFO: u64 = 303;
pub const FD_NULL: u64 = 304;
pub const FD_CHMOD: u64 = 305;
pub const SPAWN_NEW_SESSION: u64 = 1;
pub const SPAWN_NATIVE_LARGE: u64 = 2;
pub const SPAWN_NATIVE_PRIVATE: u64 = 4;
pub const EXECUTABLE_EMBEDDED: u64 = 0;
pub const EXECUTABLE_DISK: u64 = 1;

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct GenericSpawn {
    pub program: u64,
    pub program_len: u64,
    pub command: u64,
    pub command_len: u64,
    pub argv: u64,
    pub environment: u64,
    pub cwd: u64,
    pub cwd_len: u64,
    pub stdio: u64,
    pub flags: u64,
}

#[derive(Clone, Copy)]
#[repr(C)]
pub struct ExecutableInfo {
    pub source: u64,
    pub node: u64,
    pub bytes: u64,
    pub path_len: u64,
    pub sha256: [u8; 32],
    pub path: [u8; crate::MAX_PATH],
}

impl Default for ExecutableInfo {
    fn default() -> Self {
        Self {
            source: 0,
            node: 0,
            bytes: 0,
            path_len: 0,
            sha256: [0; 32],
            path: [0; crate::MAX_PATH],
        }
    }
}

pub const WAIT_EXITED: u64 = 0;
pub const WAIT_SIGNALED: u64 = 1;
pub const WAIT_FAULTED: u64 = 2;
pub const SHUTDOWN_READ: u64 = 0;
pub const SHUTDOWN_WRITE: u64 = 1;
pub const SHUTDOWN_BOTH: u64 = 2;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
#[repr(C)]
pub struct WaitStatus {
    pub status: u64,
    pub kind: u64,
    pub detail: u64,
}

pub const TTY_HANGUP: i64 = -273;
pub const NOT_TTY: i64 = -274;
pub const INTERRUPTED: i64 = -275;
pub const TTY_CANON: u64 = 1;
pub const TTY_ECHO: u64 = 2;
pub const TTY_ISIG: u64 = 4;
pub const TTY_ICRNL: u64 = 8;
pub const TTY_OPOST: u64 = 16;
pub const TTY_ONLCR: u64 = 32;
pub const SIGNAL_HUP: u64 = 1;
pub const SIGNAL_INT: u64 = 2;
pub const SIGNAL_QUIT: u64 = 3;
pub const SIGNAL_KILL: u64 = 9;
pub const SIGNAL_TERM: u64 = 15;
pub const SIGNAL_CHLD: u64 = 17;
pub const SIGNAL_WINCH: u64 = 28;
pub const SIGNAL_SUPPORTED: u64 = (1 << SIGNAL_HUP)
    | (1 << SIGNAL_INT)
    | (1 << SIGNAL_QUIT)
    | (1 << SIGNAL_KILL)
    | (1 << SIGNAL_TERM)
    | (1 << SIGNAL_CHLD)
    | (1 << SIGNAL_WINCH);

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct PtyPair {
    pub master: u64,
    pub slave: u64,
    pub token: u64,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
#[repr(C)]
pub struct Termios {
    pub flags: u64,
    pub min: u64,
    pub time: u64,
}

impl Termios {
    pub const COOKED: Self = Self {
        flags: TTY_CANON | TTY_ECHO | TTY_ISIG | TTY_ICRNL | TTY_OPOST | TTY_ONLCR,
        min: 1,
        time: 0,
    };
    pub const RAW: Self = Self {
        flags: 0,
        min: 1,
        time: 0,
    };
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
#[repr(C)]
pub struct WinSize {
    pub rows: u16,
    pub cols: u16,
    pub xpixel: u16,
    pub ypixel: u16,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct SessionInfo {
    pub pid: u64,
    pub parent: u64,
    pub session: u64,
    pub group: u64,
    pub tty: u64,
}

/// Explicit argv/environment/cwd; only the slave maps to child 0/1/2.
/// A new session, foreground group and controlling tty are installed before dispatch.
#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct PtySpawn {
    pub program: u64,
    pub program_len: u64,
    pub command: u64,
    pub command_len: u64,
    pub argv: u64,
    pub environment: u64,
    pub cwd: u64,
    pub cwd_len: u64,
    pub slave: u64,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct LocalPeer {
    pub pid: u64,
    pub uid: u32,
    pub gid: u32,
}

pub const LOCAL_RIGHTS: usize = 4;
#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct LocalMessage {
    pub buffer: u64,
    pub length: u64,
    pub rights: [u64; LOCAL_RIGHTS],
    pub count: u64,
}
