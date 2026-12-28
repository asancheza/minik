pub const TTY_GET: u64 = 275;
pub const TTY_SET: u64 = 276;
pub const PROCESS_SESSION: u64 = 282;
pub const LOCAL_PAIR: u64 = 287;
pub const LOCAL_LISTEN: u64 = 288;
pub const LOCAL_CONNECT: u64 = 289;
pub const LOCAL_ACCEPT: u64 = 290;
pub const LOCAL_SEND: u64 = 291;
pub const LOCAL_RECV: u64 = 292;
pub const LOCAL_PEER: u64 = 293;
pub const FD_DUP: u64 = 294;
pub const NOT_TTY: i64 = -274;

pub const TTY_CANON: u64 = 1;
pub const TTY_ECHO: u64 = 2;
pub const TTY_ISIG: u64 = 4;
pub const TTY_ICRNL: u64 = 8;
pub const TTY_OPOST: u64 = 16;
pub const TTY_ONLCR: u64 = 32;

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

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct SessionInfo {
    pub pid: u64,
    pub parent: u64,
    pub session: u64,
    pub group: u64,
    pub tty: u64,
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
