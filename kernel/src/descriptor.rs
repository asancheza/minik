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
    File(usize),
    Pipe(usize, bool),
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
    readers: usize,
    writers: usize,
    start: usize,
    len: usize,
    bytes: [u8; PIPE_CAPACITY],
}

impl Pipe {
    const EMPTY: Self = Self {
        used: false,
        readers: 0,
        writers: 0,
        start: 0,
        len: 0,
        bytes: [0; PIPE_CAPACITY],
    };
}
static mut PIPES: [Pipe; MAX_PIPES] = [const { Pipe::EMPTY }; MAX_PIPES];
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
        if crate::process::terminal_cooked() {
            INPUT.poll(|| KEY.take().or_else(serial::read));
            INPUT.take_cancelled()
        } else {
            false
        }
    }
}

fn console_ready() -> bool {
    unsafe {
        if crate::process::terminal_cooked() {
            INPUT.poll(|| KEY.take().or_else(serial::read));
            INPUT.ready()
        } else {
            if INPUT.has_bytes() {
                return true;
            }
            if KEY.is_none() {
                KEY = serial::read();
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
                    (if p.len != 0 || p.writers == 0 { POLL_READ } else { 0 })
                        | if p.writers == 0 { POLL_HUP } else { 0 }
                }
            }
            Kind::Console => {
                let mut events = if d.flags & OPEN_WRITE != 0 { POLL_WRITE } else { 0 };
                if d.flags & OPEN_READ != 0
                    && crate::process::console_input()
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
            Kind::File(_) => {
                (if d.flags & OPEN_READ != 0 { POLL_READ } else { 0 })
                    | if d.flags & OPEN_WRITE != 0 { POLL_WRITE } else { 0 }
            }
        }
    }
}

pub fn initial() -> Result<Table, i64> {
    let mut table = EMPTY;
    for (fd, flags) in [OPEN_READ, OPEN_WRITE, OPEN_WRITE].into_iter().enumerate() {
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
    unsafe {
        DESCRIPTIONS[id].refs -= 1;
        if DESCRIPTIONS[id].refs == 0 {
            DESCRIPTIONS[id].locked = false;
            if let Kind::File(node) = DESCRIPTIONS[id].kind {
                fs::release(node);
            }
            if let Kind::Pipe(index, writing) = DESCRIPTIONS[id].kind {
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

pub async fn open(table: &mut Table, path: &str, flags: u64) -> Result<i64, i64> {
    let fd = slot(table)?;
    let description = allocate(Kind::Console, flags)?;
    match fs::open(path, flags).await {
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

pub async fn stat(table: Table, fd: u64) -> Result<FileStat, i64> {
    match unsafe { DESCRIPTIONS[id(&table, fd)?].kind } {
        Kind::File(node) => fs::stat_node(node).await,
        _ => Err(INVALID),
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
            Kind::Console => {
                if crate::process::graphical_console() {
                    return crate::graphical_console::read(output);
                }
                if !crate::process::console_input() {
                    return Err(WOULD_BLOCK);
                }
                if crate::process::terminal_cooked() {
                    INPUT.poll(|| KEY.take().or_else(serial::read));
                    return INPUT.read(output);
                }
                let byte = INPUT
                    .raw_byte()
                    .or_else(|| KEY.take())
                    .or_else(serial::read)
                    .ok_or(WOULD_BLOCK)?;
                output[0] = byte;
                Ok(1)
            }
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
            Kind::Console => {
                if crate::process::graphical_console() {
                    return crate::graphical_console::write(bytes);
                }
                serial::write(bytes);
                Ok(bytes.len())
            }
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
