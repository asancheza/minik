use crate::{fs, serial};
use minik_abi::*;

const NONE: usize = usize::MAX;
const MAX_DESCRIPTIONS: usize = 128;
const MAX_PIPES: usize = 16;
pub type Table = [usize; MAX_FDS];
pub const EMPTY: Table = [NONE; MAX_FDS];

#[derive(Clone, Copy)]
enum Kind {
    Console,
    Null,
    File(usize),
    Pipe(usize, bool),
    Pty(usize, bool),
    Local(usize, usize),
    Listener(usize),
}

pub enum Object {
    File,
    Console,
    Null,
    Pty(usize, bool, Identity),
    Pipe(usize, Identity),
    Socket(usize, Identity),
}

pub struct Status {
    pub object: Object,
    pub access: u64,
    pub append: bool,
    pub nonblocking: bool,
}

#[derive(Clone, Copy)]
pub enum Class {
    Character,
    File,
    Pipe,
    Socket,
}

pub struct Info {
    pub class: Class,
    pub flags: u64,
    pub nonblocking: bool,
}

pub fn info(table: &Table, fd: u64) -> Result<Info, i64> {
    let description = unsafe { DESCRIPTIONS[id(table, fd)?] };
    Ok(Info {
        class: match description.kind {
            Kind::Console | Kind::Null | Kind::Pty(..) => Class::Character,
            Kind::File(_) => Class::File,
            Kind::Pipe(..) => Class::Pipe,
            Kind::Local(..) | Kind::Listener(_) => Class::Socket,
        },
        flags: description.flags,
        nonblocking: description.nonblocking,
    })
}

#[derive(Clone, Copy)]
struct Description {
    refs: usize,
    kind: Kind,
    flags: u64,
    offset: usize,
    locked: bool,
    nonblocking: bool,
}

const FREE: Description = Description {
    refs: 0,
    kind: Kind::Console,
    flags: 0,
    offset: 0,
    locked: false,
    nonblocking: false,
};
static mut DESCRIPTIONS: [Description; MAX_DESCRIPTIONS] = [FREE; MAX_DESCRIPTIONS];
static mut LOCKS: [crate::jobs::Mutex; MAX_DESCRIPTIONS] =
    [const { crate::jobs::Mutex::NEW }; MAX_DESCRIPTIONS];

async fn lease(id: usize) -> crate::jobs::Guard {
    unsafe { crate::jobs::acquire(core::ptr::addr_of_mut!(LOCKS[id])).await }
}

struct Pipe {
    used: bool,
    identity: Identity,
    readers: usize,
    writers: usize,
    start: usize,
    len: usize,
    bytes: [u8; PIPE_CAPACITY],
}

impl Pipe {
    const EMPTY: Self = Self {
        used: false,
        identity: crate::access::ROOT,
        readers: 0,
        writers: 0,
        start: 0,
        len: 0,
        bytes: [0; PIPE_CAPACITY],
    };
}
static mut PIPES: [Pipe; MAX_PIPES] = [const { Pipe::EMPTY }; MAX_PIPES];
const LOCAL_CAPACITY: usize = 4096;
const MAX_LOCAL: usize = 16;
#[derive(Clone, Copy)]
struct Rights {
    at: u64,
    ids: [usize; LOCAL_RIGHTS],
    count: usize,
}
impl Rights {
    const EMPTY: Self = Self {
        at: 0,
        ids: [NONE; LOCAL_RIGHTS],
        count: 0,
    };
}
struct Channel {
    bytes: [u8; LOCAL_CAPACITY],
    start: usize,
    len: usize,
    consumed: u64,
    rights: [Rights; 16],
    first: usize,
    count: usize,
}
impl Channel {
    const EMPTY: Self = Self {
        bytes: [0; LOCAL_CAPACITY],
        start: 0,
        len: 0,
        consumed: 0,
        rights: [Rights::EMPTY; 16],
        first: 0,
        count: 0,
    };
}
struct Local {
    refs: [usize; 2],
    read_closed: [bool; 2],
    write_closed: [bool; 2],
    channels: [Channel; 2],
    peers: [LocalPeer; 2],
}
impl Local {
    const EMPTY: Self = Self {
        refs: [0; 2],
        read_closed: [false; 2],
        write_closed: [false; 2],
        channels: [const { Channel::EMPTY }; 2],
        peers: [LocalPeer {
            pid: 0,
            uid: 0,
            gid: 0,
        }; 2],
    };
}
struct Listener {
    used: bool,
    path: [u8; MAX_PATH],
    len: usize,
    jail: u64,
    peer: LocalPeer,
    pending: [usize; 8],
    count: usize,
    backlog: usize,
}
impl Listener {
    const EMPTY: Self = Self {
        used: false,
        path: [0; MAX_PATH],
        len: 0,
        jail: 0,
        peer: LocalPeer {
            pid: 0,
            uid: 0,
            gid: 0,
        },
        pending: [0; 8],
        count: 0,
        backlog: 0,
    };
}
static mut LOCALS: [Local; MAX_LOCAL] = [const { Local::EMPTY }; MAX_LOCAL];
static mut LOCAL_GENERATIONS: [u64; MAX_LOCAL] = [0; MAX_LOCAL];
static mut LISTENERS: [Listener; 8] = [const { Listener::EMPTY }; 8];
static mut KEY: Option<u8> = None;
static mut INPUT: crate::console::Input = crate::console::Input::EMPTY;

pub fn reset_console() {
    if crate::process::graphical_console() {
        crate::graphical_console::reset();
        return;
    }
    unsafe {
        KEY = None;
        INPUT = crate::console::Input::EMPTY;
    }
}

pub fn switch_raw() -> Result<(), i64> {
    if crate::process::graphical_console() {
        return crate::graphical_console::switch_raw();
    }
    unsafe {
        if INPUT.can_switch_raw() {
            Ok(())
        } else {
            Err(BUSY)
        }
    }
}

pub fn poll_console() -> bool {
    if crate::process::graphical_console() {
        return crate::graphical_console::cancel();
    }
    unsafe {
        if crate::process::physical_console_cooked() {
            INPUT.poll(|| {
                KEY.take()
                    .or_else(serial::read)
                    .or_else(crate::native_console::read)
            });
            INPUT.take_cancelled()
        } else {
            false
        }
    }
}

fn console_ready() -> bool {
    unsafe {
        if crate::process::physical_console_cooked() {
            INPUT.poll(|| {
                KEY.take()
                    .or_else(serial::read)
                    .or_else(crate::native_console::read)
            });
            INPUT.ready()
        } else {
            if INPUT.has_bytes() {
                return true;
            }
            if KEY.is_none() {
                KEY = serial::read().or_else(crate::native_console::read);
            }
            KEY.is_some()
        }
    }
}

fn slot(table: &Table) -> Result<usize, i64> {
    table.iter().position(|&id| id == NONE).ok_or(NO_FDS)
}

fn allocate(kind: Kind, flags: u64) -> Result<usize, i64> {
    unsafe {
        let id = DESCRIPTIONS
            .iter()
            .position(|d| d.refs == 0)
            .ok_or(NO_FDS)?;
        DESCRIPTIONS[id] = Description {
            refs: 1,
            kind,
            flags,
            offset: 0,
            locked: false,
            nonblocking: false,
        };
        Ok(id)
    }
}

fn id(table: &Table, fd: u64) -> Result<usize, i64> {
    table
        .get(usize::try_from(fd).map_err(|_| BAD_FD)?)
        .copied()
        .filter(|&id| id != NONE)
        .ok_or(BAD_FD)
}

pub fn check_access(table: &Table, fd: u64, required: u64) -> Result<(), i64> {
    let id = id(table, fd)?;
    if unsafe { DESCRIPTIONS[id].flags } & required != required {
        return Err(BAD_FD);
    }
    Ok(())
}

pub fn flags(table: &Table, fd: u64, flags: Option<u64>) -> Result<i64, i64> {
    let id = id(table, fd)?;
    unsafe {
        if let Some(flags) = flags {
            if flags & !FD_NONBLOCK != 0 {
                return Err(INVALID);
            }
            if matches!(DESCRIPTIONS[id].kind, Kind::Console)
                && DESCRIPTIONS[id].flags & OPEN_READ != 0
                && !crate::process::console_set_description(id)
            {
                return Err(PERMISSION);
            }
            DESCRIPTIONS[id].nonblocking = flags != 0;
        }
        Ok(if DESCRIPTIONS[id].nonblocking {
            FD_NONBLOCK as i64
        } else {
            0
        })
    }
}

pub fn blocking(table: &Table, fd: u64) -> bool {
    id(table, fd).is_ok_and(|id| unsafe { !DESCRIPTIONS[id].nonblocking })
}

pub fn status(table: &Table, fd: u64) -> Result<Status, i64> {
    let description = unsafe { DESCRIPTIONS[id(table, fd)?] };
    let object = match description.kind {
        Kind::File(_) => Object::File,
        Kind::Console => Object::Console,
        Kind::Null => Object::Null,
        Kind::Pty(index, master) => Object::Pty(index, master, crate::pty::identity(index)?),
        Kind::Pipe(index, _) => Object::Pipe(index, unsafe { PIPES[index].identity }),
        Kind::Local(index, side) => {
            let peer = unsafe { LOCALS[index].peers[side] };
            Object::Socket(index * 2 + side, Identity { uid: peer.uid, gid: peer.gid })
        }
        Kind::Listener(index) => {
            let peer = unsafe { LISTENERS[index].peer };
            Object::Socket(MAX_LOCAL * 2 + index, Identity { uid: peer.uid, gid: peer.gid })
        }
    };
    Ok(Status {
        object,
        access: description.flags & (OPEN_READ | OPEN_WRITE),
        append: description.flags & OPEN_APPEND != 0,
        nonblocking: description.nonblocking,
    })
}

pub fn count(table: &Table) -> i64 {
    table.iter().filter(|&&id| id != NONE).count() as i64
}

pub fn events(table: &Table, fd: i64, graphical: bool) -> u64 {
    if fd < 0 {
        return 0;
    }
    let Ok(id) = id(table, fd as u64) else {
        return POLL_INVALID;
    };
    unsafe {
        let d = DESCRIPTIONS[id];
        match d.kind {
            Kind::Listener(index) => {
                if LISTENERS[index].count != 0 {
                    POLL_READ
                } else {
                    0
                }
            }
            Kind::Local(index, side) => {
                let local = &LOCALS[index];
                let eof = local.read_closed[side]
                    || local.write_closed[1 - side]
                    || local.refs[1 - side] == 0;
                let broken = local.write_closed[side]
                    || local.read_closed[1 - side]
                    || local.refs[1 - side] == 0;
                (if local.channels[side].len != 0 || eof {
                    POLL_READ
                } else {
                    0
                }) | (if !broken
                    && local.channels[1 - side].len < LOCAL_CAPACITY
                    && local.channels[1 - side].count < 16
                {
                    POLL_WRITE
                } else {
                    0
                }) | (if eof { POLL_HUP } else { 0 })
                    | (if broken { POLL_ERROR } else { 0 })
            }
            Kind::Pty(index, master) => {
                let events = crate::pty::events(index, master);
                if !master
                    && events & POLL_HUP == 0
                    && !crate::process::terminal_selected(index)
                {
                    events & !POLL_READ
                } else {
                    events
                }
            }
            Kind::Pipe(index, writing) => {
                let p = &PIPES[index];
                if writing {
                    if p.readers == 0 {
                        POLL_HUP | POLL_ERROR
                    } else if p.len < PIPE_CAPACITY {
                        POLL_WRITE
                    } else {
                        0
                    }
                } else {
                    (if p.len != 0 || p.writers == 0 {
                        POLL_READ
                    } else {
                        0
                    }) | if p.writers == 0 { POLL_HUP } else { 0 }
                }
            }
            Kind::Console => {
                let authorized = crate::process::console_description(id);
                let mut events = if d.flags & OPEN_WRITE != 0 {
                    if d.flags & OPEN_READ == 0 || authorized {
                        POLL_WRITE
                    } else {
                        0
                    }
                } else {
                    0
                };
                if d.flags & OPEN_READ != 0
                    && authorized
                    && if graphical {
                        crate::graphical_console::ready(false)
                    } else {
                        console_ready()
                    }
                {
                    events |= POLL_READ;
                }
                events
            }
            Kind::File(_) | Kind::Null => {
                (if d.flags & OPEN_READ != 0 {
                    POLL_READ
                } else {
                    0
                }) | if d.flags & OPEN_WRITE != 0 {
                    POLL_WRITE
                } else {
                    0
                }
            }
        }
    }
}

pub fn initial() -> Result<Table, i64> {
    let mut table = EMPTY;
    for (fd, flags) in [OPEN_READ | OPEN_WRITE, OPEN_WRITE, OPEN_WRITE]
        .into_iter()
        .enumerate()
    {
        match allocate(Kind::Console, flags) {
            Ok(id) => table[fd] = id,
            Err(error) => {
                release(&mut table);
                return Err(error);
            }
        }
    }
    Ok(table)
}

pub fn graphical_initial(owner: u64, token: u64) -> Result<Table, i64> {
    let index = crate::pty::reopen(token, owner)?;
    slave_initial(index)
}

pub fn pty_initial(index: usize) -> Result<Table, i64> {
    crate::pty::retain_slave(index)?;
    slave_initial(index)
}

fn slave_initial(index: usize) -> Result<Table, i64> {
    let id = match allocate(Kind::Pty(index, false), OPEN_READ | OPEN_WRITE) {
        Ok(id) => id,
        Err(error) => {
            crate::pty::close(index, false);
            return Err(error);
        }
    };
    let mut table = EMPTY;
    unsafe {
        DESCRIPTIONS[id].refs = 3;
    }
    table[..3].fill(id);
    Ok(table)
}

pub fn inherit(source: &Table, stdio: Option<[u64; 3]>) -> Result<Table, i64> {
    let mut table = EMPTY;
    if let Some(fds) = stdio {
        for (index, fd) in fds.into_iter().enumerate() {
            table[index] = id(source, fd)?;
        }
    } else {
        table = *source;
    }
    unsafe {
        for &id in &table {
            if id != NONE {
                DESCRIPTIONS[id].refs += 1;
            }
        }
    }
    Ok(table)
}

pub fn close(table: &mut Table, fd: u64) -> Result<(), i64> {
    let id = id(table, fd)?;
    table[fd as usize] = NONE;
    crate::process::console_alias_closed(id);
    drop_ref(id);
    Ok(())
}

pub fn release(table: &mut Table) {
    for fd in 0..MAX_FDS {
        if table[fd] != NONE {
            close(table, fd as u64).expect("live descriptor");
        }
    }
}

pub fn dup2(table: &mut Table, from: u64, to: u64) -> Result<i64, i64> {
    let source = id(table, from)?;
    if to >= MAX_FDS as u64 {
        return Err(BAD_FD);
    }
    if from != to {
        if table[to as usize] != NONE {
            close(table, to)?;
        }
        unsafe {
            DESCRIPTIONS[source].refs += 1;
        }
        table[to as usize] = source;
    }
    Ok(to as i64)
}

pub fn validate_stdio(table: &Table, fds: &[u64; 3]) -> Result<(), i64> {
    for &fd in fds {
        id(table, fd)?;
    }
    Ok(())
}

pub fn null(table: &mut Table, flags: u64) -> Result<i64, i64> {
    if flags == 0 || flags & !(OPEN_READ | OPEN_WRITE) != 0 {
        return Err(INVALID);
    }
    let fd = slot(table)?;
    let description = allocate(Kind::Null, flags)?;
    table[fd] = description;
    Ok(fd as i64)
}

pub async fn chmod(table: Table, fd: u64, mode: u64) -> Result<(), i64> {
    let Kind::File(node) = (unsafe { DESCRIPTIONS[id(&table, fd)?].kind }) else {
        return Err(INVALID);
    };
    fs::chmod_node(node, mode).await
}

pub async fn open(
    table: &mut Table,
    path: &str,
    flags: u64,
    mode: Option<u64>,
) -> Result<i64, i64> {
    fs::open_flags(flags, mode)?;
    let fd = slot(table)?;
    let description = allocate(Kind::Console, flags)?;
    match fs::open(path, flags, mode).await {
        Ok(node) => unsafe {
            fs::retain(node);
            DESCRIPTIONS[description].kind = Kind::File(node);
            table[fd] = description;
            Ok(fd as i64)
        },
        Err(error) => {
            unsafe {
                DESCRIPTIONS[description].refs = 0;
            }
            Err(error)
        }
    }
}

pub fn pipe(table: &mut Table) -> Result<[u64; 2], i64> {
    let read = slot(table)?;
    let mut probe = *table;
    probe[read] = 0;
    let write = slot(&probe)?;
    unsafe {
        let index = PIPES.iter().position(|p| !p.used).ok_or(NO_FDS)?;
        let reader = allocate(Kind::Pipe(index, false), OPEN_READ)?;
        let writer = match allocate(Kind::Pipe(index, true), OPEN_WRITE) {
            Ok(id) => id,
            Err(error) => {
                DESCRIPTIONS[reader].refs = 0;
                return Err(error);
            }
        };
        PIPES[index] = Pipe {
            used: true,
            identity: crate::process::identity(),
            readers: 1,
            writers: 1,
            ..Pipe::EMPTY
        };
        table[read] = reader;
        table[write] = writer;
    }
    Ok([read as u64, write as u64])
}

pub fn console(table: &Table, fd: u64) -> Result<bool, i64> {
    Ok(unsafe { matches!(DESCRIPTIONS[id(table, fd)?].kind, Kind::Console) })
}

pub fn terminal(table: &Table, fd: u64) -> Result<bool, i64> {
    Ok(unsafe {
        matches!(DESCRIPTIONS[id(table, fd)?].kind, Kind::Console | Kind::Pty(_, false))
    })
}

pub fn pty_index(table: &Table, fd: u64) -> Result<(usize, bool), i64> {
    match unsafe { DESCRIPTIONS[id(table, fd)?].kind } {
        Kind::Pty(index, master) => Ok((index, master)),
        _ => Err(NOT_TTY),
    }
}

pub fn pty_open(table: &mut Table, owner: u64) -> Result<PtyPair, i64> {
    let master = slot(table)?;
    let mut probe = *table;
    probe[master] = 0;
    let slave = slot(&probe)?;
    let first = allocate(Kind::Console, OPEN_READ | OPEN_WRITE)?;
    let second = match allocate(Kind::Console, OPEN_READ | OPEN_WRITE) {
        Ok(id) => id,
        Err(error) => {
            unsafe { DESCRIPTIONS[first].refs = 0 };
            return Err(error);
        }
    };
    let (index, token) = match crate::pty::allocate(owner) {
        Ok(pair) => pair,
        Err(error) => {
            unsafe {
                DESCRIPTIONS[first].refs = 0;
                DESCRIPTIONS[second].refs = 0;
            }
            return Err(error);
        }
    };
    unsafe {
        DESCRIPTIONS[first].kind = Kind::Pty(index, true);
        DESCRIPTIONS[second].kind = Kind::Pty(index, false);
    }
    table[master] = first;
    table[slave] = second;
    Ok(PtyPair { master: master as u64, slave: slave as u64, token })
}

pub fn pty_slave(table: &mut Table, token: u64, owner: u64) -> Result<i64, i64> {
    let fd = slot(table)?;
    let description = allocate(Kind::Console, OPEN_READ | OPEN_WRITE)?;
    let index = match crate::pty::reopen(token, owner) {
        Ok(index) => index,
        Err(error) => {
            unsafe { DESCRIPTIONS[description].refs = 0 };
            return Err(error);
        }
    };
    unsafe { DESCRIPTIONS[description].kind = Kind::Pty(index, false) };
    table[fd] = description;
    Ok(fd as i64)
}

pub async fn stat(table: Table, fd: u64) -> Result<FileStat, i64> {
    match unsafe { DESCRIPTIONS[id(&table, fd)?].kind } {
        Kind::File(node) => fs::stat_node(node).await,
        _ => Err(INVALID),
    }
}

pub struct RegularFile {
    description: usize,
    pub node: usize,
}

impl Drop for RegularFile {
    fn drop(&mut self) {
        drop_ref(self.description);
    }
}

impl RegularFile {
    pub fn read_granule(&self) -> usize {
        fs::read_granule(self.node)
    }
    pub async fn read_at(&self, offset: usize, bytes: &mut [u8]) -> Result<usize, i64> {
        let _lease = lease(self.description).await;
        fs::read_at(self.node, offset, bytes).await
    }
    pub async fn stat(&self) -> Result<FileStat, i64> {
        fs::stat_node(self.node).await
    }
}

pub fn regular_file(table: Table, fd: u64) -> Result<RegularFile, i64> {
    let description = id(&table, fd)?;
    unsafe {
        let d = DESCRIPTIONS[description];
        let Kind::File(node) = d.kind else { return Err(INVALID) };
        if d.flags & OPEN_READ == 0 {
            return Err(BAD_FD);
        }
        DESCRIPTIONS[description].refs += 1;
        Ok(RegularFile { description, node })
    }
}

pub fn lock(table: &Table, fd: u64, operation: u64) -> Result<(), i64> {
    let owner = id(table, fd)?;
    unsafe {
        let Kind::File(node) = DESCRIPTIONS[owner].kind else {
            return Err(INVALID);
        };
        match operation {
            LOCK_EXCLUSIVE => {
                if DESCRIPTIONS.iter().enumerate().any(|(index, description)| {
                    index != owner
                        && description.refs != 0
                        && description.locked
                        && matches!(description.kind, Kind::File(other) if other == node)
                }) {
                    return Err(WOULD_BLOCK);
                }
                DESCRIPTIONS[owner].locked = true;
            }
            LOCK_UNLOCK => {
                if !DESCRIPTIONS[owner].locked {
                    return Err(PERMISSION);
                }
                DESCRIPTIONS[owner].locked = false;
            }
            _ => return Err(INVALID),
        }
    }
    Ok(())
}

pub fn ready(table: &Table, fd: u64, writing: bool, graphical: bool) -> bool {
    let Ok(id) = id(table, fd) else {
        return true;
    };
    unsafe {
        match DESCRIPTIONS[id].kind {
            Kind::Local(..) => {
                events(table, fd as i64, graphical)
                    & (if writing {
                        POLL_WRITE | POLL_ERROR
                    } else {
                        POLL_READ | POLL_HUP
                    })
                    != 0
            }
            Kind::Listener(_) => events(table, fd as i64, graphical) & POLL_READ != 0,
            Kind::Pty(index, master) => {
                crate::pty::events(index, master)
                    & (if writing { POLL_WRITE } else { POLL_READ } | POLL_HUP | POLL_ERROR)
                    != 0
            }
            Kind::Console if graphical => crate::graphical_console::ready(writing),
            Kind::Console if !writing => console_ready(),
            Kind::Pipe(index, _) => {
                let p = &PIPES[index];
                if writing {
                    p.readers == 0 || p.len < PIPE_CAPACITY
                } else {
                    p.writers == 0 || p.len > 0
                }
            }
            _ => true,
        }
    }
}

pub async fn read(table: Table, fd: u64, output: &mut [u8]) -> Result<usize, i64> {
    let id = id(&table, fd)?;
    let _lease = lease(id).await;
    unsafe {
        let d = DESCRIPTIONS[id];
        if d.flags & OPEN_READ == 0 {
            return Err(BAD_FD);
        }
        if output.is_empty() {
            return Ok(0);
        }
        match d.kind {
            Kind::Listener(_) => Err(INVALID),
            Kind::Local(index, side) => {
                let (len, rights) = local_read(index, side, output)?;
                if let Some(transfer) = console_transfer(index, side, rights) {
                    crate::process::console_discarded(transfer);
                }
                for &id in &rights.ids[..rights.count] {
                    drop_ref(id);
                }
                Ok(len)
            }
            Kind::Console => {
                if crate::process::graphical_console() {
                    return crate::graphical_console::read(output);
                }
                if !crate::process::console_description(id) {
                    return Err(WOULD_BLOCK);
                }
                if crate::process::physical_console_cooked() {
                    INPUT.poll(|| {
                        KEY.take()
                            .or_else(serial::read)
                            .or_else(crate::native_console::read)
                    });
                    return INPUT.read(output);
                }
                let byte = INPUT
                    .raw_byte()
                    .or_else(|| KEY.take())
                    .or_else(serial::read)
                    .or_else(crate::native_console::read)
                    .ok_or(WOULD_BLOCK)?;
                output[0] = byte;
                Ok(1)
            }
            Kind::Pty(index, master) => {
                let (session, group) = crate::pty::control(index);
                if !master
                    && crate::pty::events(index, master) & POLL_HUP == 0
                    && !crate::process::terminal_access(crate::pty::token(index), session, group)
                {
                    return Err(PERMISSION);
                }
                if !master
                    && crate::pty::events(index, master) & POLL_HUP == 0
                    && !crate::process::terminal_selected(index)
                {
                    return Err(WOULD_BLOCK);
                }
                crate::pty::read(index, master, output)
            }
            Kind::Null => Ok(0),
            Kind::File(node) => {
                let len = fs::read_at(node, d.offset, output).await?;
                DESCRIPTIONS[id].offset += len;
                Ok(len)
            }
            Kind::Pipe(index, _) => {
                let p = &mut PIPES[index];
                if p.len == 0 && p.writers > 0 {
                    return Err(WOULD_BLOCK);
                }
                let len = output.len().min(p.len);
                for byte in &mut output[..len] {
                    *byte = p.bytes[p.start];
                    p.start = (p.start + 1) % PIPE_CAPACITY;
                }
                p.len -= len;
                Ok(len)
            }
        }
    }
}

pub async fn write(table: Table, fd: u64, bytes: &[u8]) -> Result<usize, i64> {
    let id = id(&table, fd)?;
    let _lease = lease(id).await;
    unsafe {
        let d = DESCRIPTIONS[id];
        if d.flags & OPEN_WRITE == 0 {
            return Err(BAD_FD);
        }
        if bytes.is_empty() {
            return Ok(0);
        }
        match d.kind {
            Kind::Listener(_) => Err(INVALID),
            Kind::Local(index, side) => local_send_ids(index, side, bytes, Rights::EMPTY),
            Kind::Console => {
                if crate::process::graphical_console() {
                    return crate::graphical_console::write(bytes);
                }
                if d.flags & OPEN_READ != 0 && !crate::process::console_description(id) {
                    return Err(PERMISSION);
                }
                serial::write(bytes);
                Ok(bytes.len())
            }
            Kind::Pty(index, master) => crate::pty::write(index, master, bytes),
            Kind::Null => Ok(bytes.len()),
            Kind::File(node) => {
                let _storage = fs::file_lease(node).await;
                let offset = if d.flags & OPEN_APPEND != 0 {
                    fs::size(node).await?
                } else {
                    d.offset
                };
                let len = fs::write_at(node, offset, bytes).await?;
                DESCRIPTIONS[id].offset = offset + len;
                Ok(len)
            }
            Kind::Pipe(index, _) => {
                let p = &mut PIPES[index];
                if p.readers == 0 {
                    return Err(BROKEN_PIPE);
                }
                if p.len == PIPE_CAPACITY {
                    return Err(WOULD_BLOCK);
                }
                let len = bytes.len().min(PIPE_CAPACITY - p.len);
                for &byte in &bytes[..len] {
                    p.bytes[(p.start + p.len) % PIPE_CAPACITY] = byte;
                    p.len += 1;
                }
                Ok(len)
            }
        }
    }
}

pub async fn seek(table: Table, fd: u64, offset: i64, whence: u64) -> Result<i64, i64> {
    let id = id(&table, fd)?;
    let _lease = lease(id).await;
    unsafe {
        let d = DESCRIPTIONS[id];
        let Kind::File(node) = d.kind else {
            return Err(INVALID);
        };
        let base = match whence {
            0 => 0,
            1 => d.offset,
            2 => fs::size(node).await?,
            _ => return Err(INVALID),
        };
        let position = (base as i64).checked_add(offset).ok_or(INVALID)?;
        if position < 0 {
            return Err(INVALID);
        }

        // Bound positions so offset arithmetic cannot overflow, including on embedded ELFs.
        if position as u64 > fs::capacity(node).await? as u64 {
            return Err(TOO_LARGE);
        }
        DESCRIPTIONS[id].offset = position as usize;
        Ok(position)
    }
}

pub async fn truncate(table: Table, fd: u64, length: usize) -> Result<(), i64> {
    let id = id(&table, fd)?;
    let _lease = lease(id).await;
    let d = unsafe { DESCRIPTIONS[id] };
    if d.flags & OPEN_WRITE == 0 {
        return Err(BAD_FD);
    }
    let Kind::File(node) = d.kind else {
        return Err(INVALID);
    };
    let _storage = fs::file_lease(node).await;
    // Resize never changes this shared open-description's offset.
    fs::truncate(node, length).await
}

pub async fn sync(table: Table, fd: u64) -> Result<(), i64> {
    let id = id(&table, fd)?;
    let _lease = lease(id).await;
    let Kind::File(node) = (unsafe { DESCRIPTIONS[id].kind }) else {
        return Err(INVALID);
    };
    let _storage = fs::file_lease(node).await;
    fs::sync(node).await
}


fn drop_ref(id: usize) {
    unsafe {
        if DESCRIPTIONS[id].refs == 1 && matches!(DESCRIPTIONS[id].kind, Kind::Console) {
            crate::process::console_description_closed(id);
        }
        DESCRIPTIONS[id].refs -= 1;
        if DESCRIPTIONS[id].refs == 0 {
            DESCRIPTIONS[id].locked = false;
            match DESCRIPTIONS[id].kind {
                Kind::File(node) => fs::release(node),
                Kind::Local(index, side) => local_close(index, side),
                Kind::Listener(index) => {
                    let pending = LISTENERS[index].pending;
                    let count = LISTENERS[index].count;
                    LISTENERS[index] = Listener::EMPTY;
                    for &local in &pending[..count] {
                        local_close(local, 1);
                    }
                }
                Kind::Pty(index, master) => crate::pty::close(index, master),
                Kind::Console | Kind::Null => {}
                Kind::Pipe(index, writing) => {
                    let pipe = &mut PIPES[index];
                    if writing {
                        pipe.writers -= 1;
                    } else {
                        pipe.readers -= 1;
                    }
                    if pipe.readers == 0 && pipe.writers == 0 {
                        *pipe = Pipe::EMPTY;
                    }
                }
            }
        }
    }
}


#[derive(Clone, Copy)]
pub struct ConsoleTransfer {
    pub connection: u64,
    pub generation: u64,
    pub at: u64,
    pub description: usize,
    pub receiver: u64,
}


fn local_close(index: usize, side: usize) {
    unsafe {
        crate::process::console_connection_closed(index, LOCAL_GENERATIONS[index]);
        LOCALS[index].refs[side] -= 1;
        if LOCALS[index].refs[side] == 0 {
            LOCALS[index].write_closed[side] = true;
            local_stop_read(index, side);
        }
        if LOCALS[index].refs == [0, 0] {
            LOCALS[index] = Local::EMPTY;
        }
    }
}

fn local_stop_read(index: usize, side: usize) {
    unsafe {
        LOCALS[index].read_closed[side] = true;
        let channel = core::mem::replace(&mut LOCALS[index].channels[side], Channel::EMPTY);
        for n in 0..channel.count {
            let rights = channel.rights[(channel.first + n) % 16];
            for &id in &rights.ids[..rights.count] {
                drop_ref(id);
            }
        }
    }
}

pub fn local_shutdown(table: &Table, fd: u64, how: u64) -> Result<(), i64> {
    if how > SHUTDOWN_BOTH {
        return Err(INVALID);
    }
    unsafe {
        let Kind::Local(index, side) = DESCRIPTIONS[id(table, fd)?].kind else {
            return Err(INVALID);
        };
        crate::process::console_connection_closed(index, LOCAL_GENERATIONS[index]);
        if how != SHUTDOWN_WRITE {
            local_stop_read(index, side);
        }
        if how != SHUTDOWN_READ {
            LOCALS[index].write_closed[side] = true;
        }
    }
    Ok(())
}

pub fn dup(table: &mut Table, fd: u64) -> Result<i64, i64> {
    let to = slot(table)?;
    dup2(table, fd, to as u64)
}

fn local_allocate(peers: [LocalPeer; 2]) -> Result<usize, i64> {
    unsafe {
        let index = LOCALS.iter().position(|p| p.refs == [0, 0]).ok_or(NO_FDS)?;
        LOCAL_GENERATIONS[index] = LOCAL_GENERATIONS[index].checked_add(1).ok_or(TOO_LARGE)?;
        LOCALS[index] = Local {
            peers,
            refs: [1, 1],
            ..Local::EMPTY
        };
        Ok(index)
    }
}

pub fn local_pair(table: &mut Table, peer: LocalPeer) -> Result<[u64; 2], i64> {
    let first_fd = slot(table)?;
    let mut probe = *table;
    probe[first_fd] = 0;
    let second_fd = slot(&probe)?;
    let first = allocate(Kind::Console, OPEN_READ | OPEN_WRITE)?;
    let second = match allocate(Kind::Console, OPEN_READ | OPEN_WRITE) {
        Ok(id) => id,
        Err(e) => {
            drop_ref(first);
            return Err(e);
        }
    };
    let index = match local_allocate([peer; 2]) {
        Ok(index) => index,
        Err(e) => {
            drop_ref(first);
            drop_ref(second);
            return Err(e);
        }
    };
    unsafe {
        DESCRIPTIONS[first].kind = Kind::Local(index, 0);
        DESCRIPTIONS[second].kind = Kind::Local(index, 1);
    }
    table[first_fd] = first;
    table[second_fd] = second;
    Ok([first_fd as u64, second_fd as u64])
}

pub fn local_listen(
    table: &mut Table,
    path: &str,
    backlog: u64,
    jail: u64,
    peer: LocalPeer,
) -> Result<i64, i64> {
    if path.is_empty() || path.len() > MAX_PATH || !(1..=8).contains(&backlog) {
        return Err(INVALID);
    }
    let fd = slot(table)?;
    unsafe {
        if LISTENERS
            .iter()
            .any(|l| l.used && l.jail == jail && l.path[..l.len] == *path.as_bytes())
        {
            return Err(EXISTS);
        }
        let index = LISTENERS.iter().position(|l| !l.used).ok_or(NO_FDS)?;
        let description = allocate(Kind::Listener(index), OPEN_READ)?;
        let mut listener = Listener {
            used: true,
            len: path.len(),
            jail,
            peer,
            backlog: backlog as usize,
            ..Listener::EMPTY
        };
        listener.path[..path.len()].copy_from_slice(path.as_bytes());
        LISTENERS[index] = listener;
        table[fd] = description;
    }
    Ok(fd as i64)
}

pub fn local_connect(
    table: &mut Table,
    path: &str,
    jail: u64,
    peer: LocalPeer,
) -> Result<i64, i64> {
    let fd = slot(table)?;
    unsafe {
        let index = LISTENERS
            .iter()
            .position(|l| l.used && l.jail == jail && l.path[..l.len] == *path.as_bytes())
            .ok_or(NOT_FOUND)?;
        let listener = &LISTENERS[index];
        if peer.uid != 0 && peer.uid != listener.peer.uid {
            return Err(PERMISSION);
        }
        if listener.count == listener.backlog {
            return Err(WOULD_BLOCK);
        }
        let description = allocate(Kind::Console, OPEN_READ | OPEN_WRITE)?;
        let local = match local_allocate([peer, listener.peer]) {
            Ok(local) => local,
            Err(e) => {
                drop_ref(description);
                return Err(e);
            }
        };
        DESCRIPTIONS[description].kind = Kind::Local(local, 0);
        let listener = &mut LISTENERS[index];
        listener.pending[listener.count] = local;
        listener.count += 1;
        table[fd] = description;
    }
    Ok(fd as i64)
}

pub fn local_accept(table: &mut Table, fd: u64) -> Result<i64, i64> {
    let to = slot(table)?;
    unsafe {
        let Kind::Listener(index) = DESCRIPTIONS[id(table, fd)?].kind else {
            return Err(INVALID);
        };
        let l = &mut LISTENERS[index];
        if l.count == 0 {
            return Err(WOULD_BLOCK);
        }
        let description = allocate(Kind::Local(l.pending[0], 1), OPEN_READ | OPEN_WRITE)?;
        l.pending.copy_within(1..l.count, 0);
        l.count -= 1;
        table[to] = description;
    }
    Ok(to as i64)
}

pub fn local_peer(table: &Table, fd: u64) -> Result<LocalPeer, i64> {
    unsafe {
        match DESCRIPTIONS[id(table, fd)?].kind {
            Kind::Local(index, side) => Ok(LOCALS[index].peers[1 - side]),
            _ => Err(INVALID),
        }
    }
}

fn local_send_ids(index: usize, side: usize, bytes: &[u8], rights: Rights) -> Result<usize, i64> {
    if bytes.is_empty() {
        return if rights.count == 0 {
            Ok(0)
        } else {
            Err(INVALID)
        };
    }
    unsafe {
        if LOCALS[index].write_closed[side]
            || LOCALS[index].read_closed[1 - side]
            || LOCALS[index].refs[1 - side] == 0
        {
            return Err(BROKEN_PIPE);
        }
        let channel = &mut LOCALS[index].channels[1 - side];
        let len = bytes.len().min(LOCAL_CAPACITY - channel.len);
        if len == 0 || rights.count != 0 && channel.count == 16 {
            return Err(WOULD_BLOCK);
        }
        if rights.count != 0 {
            channel.rights[(channel.first + channel.count) % 16] = Rights {
                at: channel
                    .consumed
                    .checked_add(channel.len as u64)
                    .ok_or(TOO_LARGE)?,
                ..rights
            };
            channel.count += 1;
            for &id in &rights.ids[..rights.count] {
                DESCRIPTIONS[id].refs += 1;
            }
        }
        for &byte in &bytes[..len] {
            channel.bytes[(channel.start + channel.len) % LOCAL_CAPACITY] = byte;
            channel.len += 1;
        }
        Ok(len)
    }
}

pub fn local_send(table: &Table, fd: u64, bytes: &[u8], fds: &[u64]) -> Result<usize, i64> {
    let mut rights = Rights::EMPTY;
    if fds.len() > LOCAL_RIGHTS {
        return Err(TOO_LARGE);
    }
    unsafe {
        let Kind::Local(index, side) = DESCRIPTIONS[id(table, fd)?].kind else {
            return Err(INVALID);
        };
        for (n, &fd) in fds.iter().enumerate() {
            let description = id(table, fd)?;
            if matches!(
                DESCRIPTIONS[description].kind,
                Kind::Local(..) | Kind::Listener(_)
            ) {
                return Err(UNAVAILABLE);
            }
            rights.ids[n] = description;
        }
        rights.count = fds.len();
        rights.at = LOCALS[index].channels[1 - side]
            .consumed
            .checked_add(LOCALS[index].channels[1 - side].len as u64)
            .ok_or(TOO_LARGE)?;
        let len = local_send_ids(index, side, bytes, rights)?;
        if let Some(transfer) = console_transfer(index, 1 - side, rights) {
            crate::process::console_offer(transfer);
        }
        Ok(len)
    }
}

fn console_transfer(index: usize, side: usize, rights: Rights) -> Option<ConsoleTransfer> {
    unsafe {
        let mut description = None;
        for &id in &rights.ids[..rights.count] {
            let d = DESCRIPTIONS[id];
            if matches!(d.kind, Kind::Console)
                && d.flags & (OPEN_READ | OPEN_WRITE) == OPEN_READ | OPEN_WRITE
            {
                if description.is_some_and(|other| other != id) {
                    return None;
                }
                description = Some(id);
            }
        }
        description.map(|description| ConsoleTransfer {
            connection: (index * 2 + side) as u64,
            generation: LOCAL_GENERATIONS[index],
            at: rights.at,
            description,
            receiver: LOCALS[index].peers[side].pid,
        })
    }
}

pub fn local_recv_transfer(table: &Table, fd: u64, len: usize) -> Option<ConsoleTransfer> {
    unsafe {
        let Kind::Local(index, side) = DESCRIPTIONS[id(table, fd).ok()?].kind else {
            return None;
        };
        let ch = &LOCALS[index].channels[side];
        if len == 0 || ch.count == 0 || ch.rights[ch.first].at != ch.consumed {
            return None;
        }
        console_transfer(index, side, ch.rights[ch.first])
    }
}

pub fn console_id(table: &Table, fd: u64) -> Result<usize, i64> {
    let id = id(table, fd)?;
    if unsafe { matches!(DESCRIPTIONS[id].kind, Kind::Console) } {
        Ok(id)
    } else {
        Err(NOT_TTY)
    }
}

pub fn console_nonblocking(id: usize) -> bool {
    unsafe {
        assert!(DESCRIPTIONS[id].refs != 0 && matches!(DESCRIPTIONS[id].kind, Kind::Console));
        DESCRIPTIONS[id].nonblocking
    }
}

pub fn restore_console_nonblocking(id: usize, nonblocking: bool) {
    unsafe {
        assert!(matches!(DESCRIPTIONS[id].kind, Kind::Console));
        DESCRIPTIONS[id].nonblocking = nonblocking;
    }
}

fn local_read(index: usize, side: usize, out: &mut [u8]) -> Result<(usize, Rights), i64> {
    if out.is_empty() {
        return Ok((0, Rights::EMPTY));
    }
    unsafe {
        let local = &mut LOCALS[index];
        if local.read_closed[side] {
            return Ok((0, Rights::EMPTY));
        }
        let ch = &mut local.channels[side];
        if ch.len == 0 && !local.write_closed[1 - side] && local.refs[1 - side] != 0 {
            return Err(WOULD_BLOCK);
        }
        let mut rights = Rights::EMPTY;
        if ch.count != 0 && ch.rights[ch.first].at == ch.consumed {
            rights = ch.rights[ch.first];
            ch.first = (ch.first + 1) % 16;
            ch.count -= 1;
        }
        let mut len = out.len().min(ch.len);
        if ch.count != 0 {
            len = len.min((ch.rights[ch.first].at - ch.consumed) as usize);
        }
        for byte in &mut out[..len] {
            *byte = ch.bytes[ch.start];
            ch.start = (ch.start + 1) % LOCAL_CAPACITY;
        }
        ch.len -= len;
        ch.consumed += len as u64;
        Ok((len, rights))
    }
}

pub fn local_recv(
    table: &mut Table,
    fd: u64,
    out: &mut [u8],
    fds: &mut [u64],
) -> Result<(usize, usize), i64> {
    unsafe {
        let Kind::Local(index, side) = DESCRIPTIONS[id(table, fd)?].kind else {
            return Err(INVALID);
        };
        let ch = &LOCALS[index].channels[side];
        let needed = if !out.is_empty() && ch.count != 0 && ch.rights[ch.first].at == ch.consumed {
            ch.rights[ch.first].count
        } else {
            0
        };
        if needed > fds.len() || table.iter().filter(|&&id| id == NONE).count() < needed {
            return Err(NO_FDS);
        }
        let (len, rights) = local_read(index, side, out)?;
        for (n, &id) in rights.ids[..rights.count].iter().enumerate() {
            let fd = slot(table).expect("preflighted received descriptor");
            table[fd] = id;
            fds[n] = fd as u64;
        }
        Ok((len, rights.count))
    }
}

pub fn poll_mask(table: &Table, fd: i64, interest: u64) -> u64 {
    if let Ok(id) = id(table, fd as u64) {
        if unsafe { matches!(DESCRIPTIONS[id].kind, Kind::Local(..)) } {
            return interest
                | POLL_INVALID
                | if interest & POLL_READ != 0 {
                    POLL_HUP
                } else {
                    0
                }
                | if interest & POLL_WRITE != 0 {
                    POLL_ERROR
                } else {
                    0
                };
        }
    }
    interest | POLL_HUP | POLL_ERROR | POLL_INVALID
}
