use core::{mem::size_of, ptr, slice, str};
use minik_abi::*;

use crate::{
    arch::{self, Frame},
    descriptor, fs, groups, log,
    memory::{self, AddressSpace},
    net, socket,
};

const MAX_PROCESSES: usize = 16;
const MAX_TASKS: usize = 32;
const KERNEL_STACK: usize = 32 * 1024;
const THREAD_STACKS: u64 = 0x6000_0000;
const THREAD_STRIDE: u64 = 0x20000;
const STACK_TOP: u64 = 0x7000_0000;
const STACK_PAGES: u64 = 16;
const HEAP_START: u64 = 0x1000_0000;
const HEAP_END: u64 = 0x1100_0000;

#[derive(Clone, Copy, PartialEq)]
enum State {
    Free,
    Ready,
    Running,
    Waiting,
    Blocked,
    Zombie,
    Sleeping,
    Joining,
    Futex,
}

struct Process {
    pid: u64,
    parent: u64,
    state: State,
    waiter: u64,
    code: i64,
    reap: bool,
    orphan: bool,
    name: [u8; 32],
    args: [u8; MAX_ARGS],
    args_len: usize,
    heap: u64,
    space: AddressSpace,
    fds: descriptor::Table,
    identity: Identity,
}

impl Process {
    const EMPTY: Self = Self {
        pid: 0,
        parent: 0,
        state: State::Free,
        waiter: 0,
        code: 0,
        reap: false,
        orphan: false,
        name: [0; 32],
        args: [0; MAX_ARGS],
        args_len: 0,
        heap: HEAP_START,
        space: AddressSpace::EMPTY,
        fds: descriptor::EMPTY,
        identity: crate::access::ROOT,
    };
}

struct Task {
    tid: u64,
    owner: usize,
    state: State,
    frame: Frame,
    leader: bool,
    waiting: u64,
    waiter: u64,
    result_address: u64,
    code: i64,
    stack: u64,
    reap: bool,
    deadline: u64,
    futex: u64,
    io_fd: u64,
    io_write: bool,
}

impl Task {
    const EMPTY: Self = Self {
        tid: 0,
        owner: 0,
        state: State::Free,
        frame: Frame::EMPTY,
        leader: false,
        waiting: 0,
        waiter: 0,
        result_address: 0,
        code: 0,
        stack: 0,
        reap: false,
        deadline: 0,
        futex: 0,
        io_fd: 0,
        io_write: false,
    };
}

#[repr(align(16))]
struct Stacks([[u8; KERNEL_STACK]; MAX_TASKS]);

static mut STACKS: Stacks = Stacks([[0; KERNEL_STACK]; MAX_TASKS]);
static mut PROCESSES: [Process; MAX_PROCESSES] = [const { Process::EMPTY }; MAX_PROCESSES];
static mut TASKS: [Task; MAX_TASKS] = [const { Task::EMPTY }; MAX_TASKS];
static mut CURRENT: usize = 0;
static mut CURRENT_TASK: usize = MAX_TASKS - 1;
static mut NEXT_PID: u64 = 1;
static mut NEXT_TID: u64 = 1;
static mut RUN_START: Option<u64> = None;

pub fn identity() -> Identity {
    unsafe { PROCESSES[CURRENT].identity }
}

fn field<const N: usize>(data: &[u8], offset: usize) -> Result<[u8; N], i64> {
    data.get(offset..offset.checked_add(N).ok_or(INVALID)?)
        .ok_or(INVALID)?
        .try_into()
        .map_err(|_| INVALID)
}

fn elf_load(space: &mut AddressSpace, executable: &fs::Executable) -> Result<u64, i64> {
    let mut data = [0; 64];
    executable.read(0, &mut data)?;
    let data = &data[..];
    if data.get(..7) != Some(b"\x7fELF\x02\x01\x01")
        || u16::from_le_bytes(field(data, 16)?) != 2
        || u16::from_le_bytes(field(data, 18)?) != 62
        || u32::from_le_bytes(field(data, 20)?) != 1
        || u16::from_le_bytes(field(data, 52)?) != 64
        || u16::from_le_bytes(field(data, 54)?) != 56
    {
        return Err(INVALID);
    }
    let entry = u64::from_le_bytes(field(data, 24)?);
    let offset = usize::try_from(u64::from_le_bytes(field(data, 32)?)).map_err(|_| INVALID)?;
    let count = u16::from_le_bytes(field(data, 56)?) as usize;
    if count == 0 || count > 16 {
        return Err(INVALID);
    }
    if offset.checked_add(count * 56).ok_or(INVALID)? > executable.len()? {
        return Err(INVALID);
    }
    let mut valid_entry = false;
    for index in 0..count {
        let header = offset.checked_add(index * 56).ok_or(INVALID)?;
        let mut bytes = [0; 56];
        executable.read(header, &mut bytes)?;
        let header = &bytes[..];
        let kind = u32::from_le_bytes(field(header, 0)?);
        if kind == 2 || kind == 3 {
            return Err(INVALID);
        }
        if kind != 1 {
            continue;
        }
        let flags = u32::from_le_bytes(field(header, 4)?);
        let file_offset = u64::from_le_bytes(field(header, 8)?);
        let address = u64::from_le_bytes(field(header, 16)?);
        let file_size = u64::from_le_bytes(field(header, 32)?);
        let mem_size = u64::from_le_bytes(field(header, 40)?);
        let alignment = u64::from_le_bytes(field(header, 48)?);
        if file_size > mem_size
            || flags & !7 != 0
            || flags & 3 == 3
            || alignment > 1
                && (!alignment.is_power_of_two() || address % alignment != file_offset % alignment)
            || address < 0x400000
            || address.checked_add(mem_size).ok_or(INVALID)? > 0x1000000
        {
            return Err(INVALID);
        }
        if file_offset.checked_add(file_size).ok_or(INVALID)? > executable.len()? as u64 {
            return Err(INVALID);
        }
        if mem_size == 0 {
            continue;
        }
        let first = address & !0xfff;
        let last = (address + mem_size).div_ceil(PAGE_SIZE as u64) * PAGE_SIZE as u64;
        for page in (first..last).step_by(PAGE_SIZE) {
            space.map(page, flags & 2 != 0, flags & 1 != 0)?;
        }
        let mut copied = 0;
        let mut contents = [0; PAGE_SIZE];
        while copied < file_size as usize {
            let destination = address + copied as u64;
            let chunk =
                (PAGE_SIZE - destination as usize % PAGE_SIZE).min(file_size as usize - copied);
            executable.read(file_offset as usize + copied, &mut contents[..chunk])?;
            unsafe {
                ptr::copy_nonoverlapping(
                    contents.as_ptr(),
                    memory::direct(space.translate(destination, false)?),
                    chunk,
                );
            }
            copied += chunk;
        }
        valid_entry |= flags & 1 != 0 && (address..address + mem_size).contains(&entry);
    }
    if !valid_entry {
        return Err(INVALID);
    }
    for page in ((STACK_TOP - STACK_PAGES * PAGE_SIZE as u64)..STACK_TOP).step_by(PAGE_SIZE) {
        space.map(page, true, false)?;
    }
    Ok(entry)
}

pub fn spawn(command: &str, parent: u64) -> Result<u64, i64> {
    spawn_io(command, parent, None)
}

fn spawn_io(command: &str, parent: u64, stdio: Option<[u64; 3]>) -> Result<u64, i64> {
    if command.is_empty() || command.len() > MAX_ARGS || command.as_bytes().contains(&0) {
        return Err(INVALID);
    }
    let program = command.split_whitespace().next().ok_or(INVALID)?;
    let mut path = [0u8; MAX_PATH];
    let path_len = if program.starts_with('/') {
        if program.len() > path.len() {
            return Err(TOO_LARGE);
        }
        path[..program.len()].copy_from_slice(program.as_bytes());
        program.len()
    } else {
        if program.len() + 5 > path.len() {
            return Err(TOO_LARGE);
        }
        path[..5].copy_from_slice(b"/bin/");
        path[5..5 + program.len()].copy_from_slice(program.as_bytes());
        program.len() + 5
    };
    let path = str::from_utf8(&path[..path_len]).map_err(|_| INVALID)?;
    let executable = fs::executable(path)?;
    let name = path.rsplit('/').next().ok_or(INVALID)?;
    if name.len() >= 32 {
        return Err(TOO_LARGE);
    }
    unsafe {
        let index = PROCESSES
            .iter()
            .position(|process| process.state == State::Free)
            .ok_or(NO_PROCESS)?;
        let task_index = TASKS
            .iter()
            .position(|t| t.state == State::Free)
            .ok_or(NO_TASK)?;
        let mut fds = if parent == 0 {
            descriptor::initial()?
        } else {
            let source = PROCESSES
                .iter()
                .find(|p| p.pid == parent && p.state != State::Free)
                .ok_or(NO_PROCESS)?;
            descriptor::inherit(&source.fds, stdio)?
        };
        let (identity, group) = if parent == 0 {
            (crate::access::ROOT, 1)
        } else {
            let source = PROCESSES
                .iter()
                .find(|p| p.pid == parent && p.state != State::Free)
                .ok_or(NO_PROCESS)?;
            (source.identity, source.space.group)
        };
        if let Err(error) = groups::transfer(0, group, 0, 1, 1) {
            descriptor::release(&mut fds);
            return Err(error);
        }
        let process = &mut PROCESSES[index];
        process.identity = identity;
        process.space.group = group;
        let loaded = process
            .space
            .create()
            .and_then(|()| elf_load(&mut process.space, &executable));
        let entry = match loaded {
            Ok(entry) => entry,
            Err(error) => {
                process.space.destroy();
                groups::transfer(group, 0, 0, 1, 1).expect("rollback spawn quota");
                descriptor::release(&mut fds);
                return Err(error);
            }
        };
        process.pid = NEXT_PID;
        NEXT_PID += 1;
        process.parent = parent;
        process.name[..name.len()].copy_from_slice(name.as_bytes());
        process.args[..command.len()].copy_from_slice(command.as_bytes());
        process.args_len = command.len();
        process.fds = fds;
        process.state = State::Ready;
        TASKS[task_index] = Task {
            tid: NEXT_TID,
            owner: index,
            state: State::Ready,
            leader: true,
            frame: Frame {
                rip: entry,
                rsp: STACK_TOP - 8,
                ..Frame::EMPTY
            },
            ..Task::EMPTY
        };
        NEXT_TID += 1;
        Ok(process.pid)
    }
}

fn live_count() -> u64 {
    unsafe {
        PROCESSES
            .iter()
            .filter(|process| process.state != State::Free && process.state != State::Zombie)
            .count() as u64
    }
}

fn read_text(address: u64, length: u64, buffer: &mut [u8]) -> Result<&str, i64> {
    let length = usize::try_from(length).map_err(|_| TOO_LARGE)?;
    let target = buffer.get_mut(..length).ok_or(TOO_LARGE)?;
    unsafe {
        PROCESSES[CURRENT].space.read(address, target)?;
    }
    str::from_utf8(target).map_err(|_| INVALID)
}

fn write_value<T: Copy>(address: u64, value: &T) -> Result<(), i64> {
    // The ABI records have no padding and contain only initialized integer fields.
    let bytes = unsafe { slice::from_raw_parts(value as *const T as *const u8, size_of::<T>()) };
    unsafe { PROCESSES[CURRENT].space.write(address, bytes) }
}

fn read_value<T: Copy + Default>(address: u64) -> Result<T, i64> {
    let mut value = T::default();
    // Used only with ABI records whose integer fields accept every bit pattern.
    let bytes =
        unsafe { slice::from_raw_parts_mut(&mut value as *mut T as *mut u8, size_of::<T>()) };
    unsafe {
        PROCESSES[CURRENT].space.read(address, bytes)?;
    }
    Ok(value)
}

fn finish(code: i64) {
    unsafe {
        let pid = PROCESSES[CURRENT].pid;
        if pid == 1 {
            panic!("init exited with status {}", code);
        }
        socket::release(pid);
        descriptor::release(&mut PROCESSES[CURRENT].fds);
        PROCESSES[CURRENT].code = code;
        PROCESSES[CURRENT].state = State::Zombie;
        for task in TASKS
            .iter_mut()
            .filter(|t| t.state != State::Free && t.owner == CURRENT)
        {
            task.state = State::Zombie;
            task.reap = true;
        }
        let mut reap = PROCESSES[CURRENT].orphan;
        let parent = PROCESSES[CURRENT].parent;
        let waiter = PROCESSES[CURRENT].waiter;
        for task in TASKS.iter_mut() {
            if task.tid == waiter
                && task.state == State::Waiting
                && PROCESSES[task.owner].pid == parent
                && task.waiting == pid
            {
                task.frame.rax = code as u64;
                task.state = State::Ready;
                reap = true;
            }
        }
        for process in PROCESSES.iter_mut() {
            if process.state != State::Free && process.parent == pid {
                process.parent = 1;
                process.orphan = true;
                if process.state == State::Zombie {
                    process.reap = true;
                }
            }
        }
        PROCESSES[CURRENT].reap = reap;
    }
}

fn thread_create(entry: u64, argument: u64, trampoline: u64, reserved: u64) -> Result<i64, i64> {
    if reserved != 0 {
        return Err(INVALID);
    }
    unsafe {
        let process = &mut PROCESSES[CURRENT];
        process.space.check_execute(entry)?;
        process.space.check_execute(trampoline)?;
        let index = TASKS
            .iter()
            .position(|t| t.state == State::Free)
            .ok_or(NO_TASK)?;
        if process.space.remaining() < STACK_PAGES as usize + 4
            || memory::stats().1 < STACK_PAGES as usize + 4
        {
            return Err(NO_MEMORY);
        }
        groups::task(process.space.group, true)?;
        let stack = THREAD_STACKS + index as u64 * THREAD_STRIDE;
        for page in 0..STACK_PAGES {
            if let Err(error) = process
                .space
                .map(stack + page * PAGE_SIZE as u64, true, false)
            {
                for mapped in 0..page {
                    process.space.unmap(stack + mapped * PAGE_SIZE as u64);
                }
                groups::task(process.space.group, false).expect("rollback thread quota");
                return Err(error);
            }
        }
        let rsp = stack + STACK_PAGES * PAGE_SIZE as u64 - 8;
        process.space.write(rsp, &trampoline.to_ne_bytes())?;
        TASKS[index] = Task {
            tid: NEXT_TID,
            owner: CURRENT,
            state: State::Ready,
            stack,
            frame: Frame {
                rip: entry,
                rsp,
                rdi: argument,
                ..Frame::EMPTY
            },
            ..Task::EMPTY
        };
        NEXT_TID += 1;
        Ok(TASKS[index].tid as i64)
    }
}

fn thread_exit(code: i64) {
    unsafe {
        let task = &mut TASKS[CURRENT_TASK];
        task.state = State::Zombie;
        task.code = code;
        task.reap = false;
        let waiter = task.waiter;
        let target = TASKS
            .iter()
            .position(|t| t.tid == waiter && t.state == State::Joining);
        if let Some(index) = target {
            let address = TASKS[index].result_address;
            TASKS[index].frame.rax = PROCESSES[CURRENT]
                .space
                .write(address, &code.to_ne_bytes())
                .map_or_else(|error| error as u64, |()| 0);
            TASKS[index].state = State::Ready;
            TASKS[CURRENT_TASK].reap = true;
        }
        if !TASKS
            .iter()
            .any(|t| t.owner == CURRENT && !matches!(t.state, State::Free | State::Zombie))
        {
            finish(0);
        }
    }
}

fn join(tid: u64, address: u64) -> Result<i64, i64> {
    unsafe {
        PROCESSES[CURRENT]
            .space
            .check_write(address, size_of::<i64>())?;
        let index = TASKS
            .iter()
            .position(|t| t.tid == tid && t.owner == CURRENT && t.state != State::Free)
            .ok_or(NO_TASK)?;
        if index == CURRENT_TASK || TASKS[index].leader {
            return Err(DEADLOCK);
        }
        let mut cursor = index;
        for _ in 0..MAX_TASKS {
            if TASKS[cursor].state != State::Joining {
                break;
            }
            let next = TASKS[cursor].waiting;
            if next == TASKS[CURRENT_TASK].tid {
                return Err(DEADLOCK);
            }
            cursor = TASKS
                .iter()
                .position(|t| t.tid == next && t.state != State::Free)
                .ok_or(NO_TASK)?;
        }
        if TASKS[index].waiter != 0 {
            return Err(BUSY);
        }
        if TASKS[index].state == State::Zombie {
            write_value(address, &TASKS[index].code)?;
            TASKS[index].reap = true;
        } else {
            TASKS[index].waiter = TASKS[CURRENT_TASK].tid;
            TASKS[CURRENT_TASK].state = State::Joining;
            TASKS[CURRENT_TASK].waiting = tid;
            TASKS[CURRENT_TASK].result_address = address;
        }
        Ok(0)
    }
}

fn futex_address(address: u64) -> Result<u32, i64> {
    if address % 4 != 0 {
        return Err(INVALID);
    }
    unsafe {
        PROCESSES[CURRENT].space.check_write(address, 4)?;
    }
    read_value(address)
}

fn syscall(frame: &Frame) -> Result<i64, i64> {
    let (a, b, c, d) = (frame.rdi, frame.rsi, frame.rdx, frame.r10);
    let mut path_buffer = [0; MAX_PATH];
    match frame.rax {
        WRITE | FD_WRITE => {
            let mut buffer = [0; FILE_CAPACITY];
            let (fd, address, length) = if frame.rax == WRITE {
                (1, a, b)
            } else {
                (a, b, c)
            };
            let len = usize::try_from(length)
                .map_err(|_| TOO_LARGE)?
                .min(buffer.len());
            let bytes = &mut buffer[..len];
            unsafe {
                PROCESSES[CURRENT].space.read(address, bytes)?;
                Ok(descriptor::write(&PROCESSES[CURRENT].fds, fd, bytes)? as i64)
            }
        }
        READ_KEY => {
            let mut byte = [0];
            unsafe {
                match descriptor::read(&PROCESSES[CURRENT].fds, 0, &mut byte)? {
                    0 => Err(INVALID),
                    _ => Ok(byte[0] as i64),
                }
            }
        }
        FD_READ => {
            let mut buffer = [0; FILE_CAPACITY];
            let len = usize::try_from(c).map_err(|_| TOO_LARGE)?.min(buffer.len());
            unsafe {
                let process = &PROCESSES[CURRENT];
                process.space.check_write(b, len)?;
                let len = descriptor::read(&process.fds, a, &mut buffer[..len])?;
                process.space.write(b, &buffer[..len])?;
                Ok(len as i64)
            }
        }
        FD_OPEN => {
            let path = read_text(a, b, &mut path_buffer)?;
            unsafe { descriptor::open(&mut PROCESSES[CURRENT].fds, path, c) }
        }
        FD_CLOSE => unsafe {
            descriptor::close(&mut PROCESSES[CURRENT].fds, a)?;
            Ok(0)
        },
        FD_DUP2 => unsafe { descriptor::dup2(&mut PROCESSES[CURRENT].fds, a, b) },
        FD_PIPE => unsafe {
            PROCESSES[CURRENT]
                .space
                .check_write(a, size_of::<[u64; 2]>())?;
            let pair = descriptor::pipe(&mut PROCESSES[CURRENT].fds)?;
            write_value(a, &pair)?;
            Ok(0)
        },
        FD_SEEK => unsafe { descriptor::seek(&PROCESSES[CURRENT].fds, a, b as i64, c) },
        FD_CONSOLE => unsafe { Ok(i64::from(descriptor::console(&PROCESSES[CURRENT].fds, a)?)) },
        FD_LOCK => unsafe {
            descriptor::lock(&PROCESSES[CURRENT].fds, a, b)?;
            Ok(0)
        },
        IDENTITY => {
            write_value(a, &identity())?;
            Ok(0)
        }
        SET_IDENTITY => {
            let next = Identity {
                uid: u32::try_from(a).map_err(|_| INVALID)?,
                gid: u32::try_from(b).map_err(|_| INVALID)?,
            };
            if identity().uid != 0 && identity() != next {
                return Err(PERMISSION);
            }
            unsafe { PROCESSES[CURRENT].identity = next };
            Ok(0)
        }
        STAT | CHMOD | CHOWN => {
            let path = read_text(a, b, &mut path_buffer)?;
            match frame.rax {
                STAT => {
                    let stat = fs::stat(path)?;
                    write_value(c, &stat)?;
                }
                CHMOD => fs::chmod(path, c)?,
                _ => fs::chown(
                    path,
                    Identity {
                        uid: u32::try_from(c).map_err(|_| INVALID)?,
                        gid: u32::try_from(d).map_err(|_| INVALID)?,
                    },
                )?,
            }
            Ok(0)
        }
        FSTAT => {
            let stat = unsafe { descriptor::stat(&PROCESSES[CURRENT].fds, a)? };
            write_value(b, &stat)?;
            Ok(0)
        }
        GROUP_CREATE | GROUP_REMOVE | GROUP_LIMIT | GROUP_ATTACH => {
            crate::access::admin()?;
            match frame.rax {
                GROUP_CREATE => return Ok(groups::create(a)? as i64),
                GROUP_REMOVE => groups::remove(a)?,
                GROUP_LIMIT => groups::limit(a, read_value(b)?)?,
                _ => unsafe {
                    let pid = if a == 0 { PROCESSES[CURRENT].pid } else { a };
                    let index = PROCESSES
                        .iter()
                        .position(|p| p.state != State::Free && p.pid == pid)
                        .ok_or(NO_PROCESS)?;
                    let process = &mut PROCESSES[index];
                    let tasks = TASKS
                        .iter()
                        .filter(|t| t.state != State::Free && t.owner == index)
                        .count() as u64;
                    groups::transfer(process.space.group, b, process.space.owned(), tasks, 1)?;
                    process.space.group = b;
                },
            }
            Ok(0)
        }
        GROUP_INFO => {
            let handle = if a == 0 {
                unsafe { PROCESSES[CURRENT].space.group }
            } else {
                a
            };
            write_value(b, &groups::info(handle, crate::clock::micros())?)?;
            Ok(0)
        }
        EXIT => {
            finish(a as u8 as i64);
            Ok(0)
        }
        SPAWN | SPAWN_IO => {
            let mut buffer = [0; MAX_ARGS];
            let command = read_text(a, b, &mut buffer)?;
            let parent = unsafe { PROCESSES[CURRENT].pid };
            let stdio = if frame.rax == SPAWN_IO {
                Some(read_value::<[u64; 3]>(c)?)
            } else {
                None
            };
            Ok(spawn_io(command, parent, stdio)? as i64)
        }
        WAIT => unsafe {
            let parent = PROCESSES[CURRENT].pid;
            let index = PROCESSES
                .iter()
                .position(|process| {
                    process.state != State::Free && process.pid == a && process.parent == parent
                })
                .ok_or(NO_PROCESS)?;
            if PROCESSES[index].waiter != 0 {
                return Err(BUSY);
            }
            if PROCESSES[index].state == State::Zombie {
                PROCESSES[index].reap = true;
                Ok(PROCESSES[index].code)
            } else {
                PROCESSES[index].waiter = TASKS[CURRENT_TASK].tid;
                TASKS[CURRENT_TASK].state = State::Waiting;
                TASKS[CURRENT_TASK].waiting = a;
                Ok(0)
            }
        },
        YIELD => Ok(0),
        SLEEP_MS => unsafe {
            if a > MAX_SLEEP_MS {
                return Err(INVALID);
            }
            if a != 0 {
                TASKS[CURRENT_TASK].deadline = crate::clock::millis() + a;
                TASKS[CURRENT_TASK].state = State::Sleeping;
            }
            Ok(0)
        },
        THREAD_CREATE => thread_create(a, b, c, d),
        THREAD_EXIT => {
            thread_exit(a as i64);
            Ok(0)
        }
        THREAD_JOIN => join(a, b),
        TASK_ID => unsafe { Ok(TASKS[CURRENT_TASK].tid as i64) },
        FUTEX_WAIT => unsafe {
            if b > u32::MAX as u64 || c > MAX_SLEEP_MS {
                return Err(INVALID);
            }
            if futex_address(a)? != b as u32 {
                return Err(WOULD_BLOCK);
            }
            let task = &mut TASKS[CURRENT_TASK];
            task.futex = a;
            task.deadline = if c == 0 {
                0
            } else {
                crate::clock::millis() + c
            };
            task.state = State::Futex;
            Ok(0)
        },
        FUTEX_WAKE => unsafe {
            futex_address(a)?;
            if b > MAX_TASKS as u64 {
                return Err(INVALID);
            }
            let mut count = 0;
            for task in TASKS.iter_mut() {
                if count < b
                    && task.owner == CURRENT
                    && task.state == State::Futex
                    && task.futex == a
                {
                    task.state = State::Ready;
                    task.deadline = 0;
                    count += 1;
                }
            }
            Ok(count as i64)
        },
        UNIX_TIME => crate::security::unix_time(),
        MONOTONIC_MS => Ok(crate::clock::millis() as i64),
        RANDOM_BYTES => {
            let mut bytes = [0; 256];
            let length = usize::try_from(b).map_err(|_| TOO_LARGE)?;
            let bytes = bytes
                .get_mut(..length)
                .filter(|b| !b.is_empty())
                .ok_or(INVALID)?;
            unsafe {
                PROCESSES[CURRENT].space.check_write(a, length)?;
            }
            crate::security::random(bytes)?;
            unsafe {
                PROCESSES[CURRENT].space.write(a, bytes)?;
            }
            Ok(length as i64)
        }
        READ_DIR => {
            let path = read_text(a, b, &mut path_buffer)?;
            if let Some(entry) = fs::read_dir(path, c as usize)? {
                write_value(d, &entry)?;
                Ok(1)
            } else {
                Ok(0)
            }
        }
        READ_FILE => {
            let path = read_text(a, b, &mut path_buffer)?;
            let mut data = [0; FILE_CAPACITY];
            let capacity = data.len().min(d as usize);
            let length = fs::read(path, &mut data[..capacity])?;
            unsafe {
                PROCESSES[CURRENT].space.write(c, &data[..length])?;
            }
            Ok(length as i64)
        }
        GET_ARGS => unsafe {
            let process = &PROCESSES[CURRENT];
            if b < process.args_len as u64 {
                return Err(TOO_LARGE);
            }
            process.space.write(a, &process.args[..process.args_len])?;
            Ok(process.args_len as i64)
        },
        MEMORY_INFO => {
            let (total, free) = memory::stats();
            write_value(
                a,
                &MemoryInfo {
                    total_pages: total as u64,
                    free_pages: free as u64,
                    processes: live_count(),
                },
            )?;
            Ok(0)
        }
        ALLOC_PAGES => unsafe {
            if a == 0 || a > 64 {
                return Err(INVALID);
            }
            let process = &mut PROCESSES[CURRENT];
            let end = process.heap + a * PAGE_SIZE as u64;
            if end > HEAP_END
                || process.space.remaining() < a as usize + 4
                || memory::stats().1 < a as usize + 4
            {
                return Err(NO_MEMORY);
            }
            let start = process.heap;
            for page in (start..end).step_by(PAGE_SIZE) {
                if let Err(error) = process.space.map(page, true, false) {
                    for mapped in (start..page).step_by(PAGE_SIZE) {
                        process.space.unmap(mapped);
                    }
                    return Err(error);
                }
            }
            process.heap = end;
            Ok(start as i64)
        },
        CREATE_FILE | MAKE_DIR => {
            let path = read_text(a, b, &mut path_buffer)?;
            fs::create(path, frame.rax == MAKE_DIR)?;
            Ok(0)
        }
        HALT => {
            crate::access::admin()?;
            if crate::storage::info().mounted != 0 {
                crate::storage::flush()?;
            }
            log!("minik: halted\n");
            arch::poweroff()
        }
        FILE_LIMIT => {
            let path = read_text(a, b, &mut path_buffer)?;
            Ok(fs::path_capacity(path)? as i64)
        }
        STORAGE_INFO => {
            write_value(a, &crate::storage::info())?;
            Ok(0)
        }
        STORAGE_FLUSH => {
            crate::access::admin()?;
            crate::storage::flush()?;
            Ok(0)
        }
        WRITE_FILE => {
            let path = read_text(a, b, &mut path_buffer)?;
            let mut data = [0; FILE_CAPACITY];
            let length = usize::try_from(d).map_err(|_| TOO_LARGE)?;
            let data = data.get_mut(..length).ok_or(TOO_LARGE)?;
            unsafe {
                PROCESSES[CURRENT].space.read(c, data)?;
            }
            fs::write(path, data)?;
            Ok(length as i64)
        }
        PROCESS_INFO => unsafe {
            let process = PROCESSES
                .iter()
                .filter(|process| process.state != State::Free)
                .nth(a as usize);
            if let Some(process) = process {
                let info = ProcessInfo {
                    pid: process.pid,
                    parent: process.parent,
                    state: if process.state == State::Zombie {
                        4
                    } else if process.pid == PROCESSES[CURRENT].pid {
                        2
                    } else if TASKS
                        .iter()
                        .any(|t| t.state == State::Ready && PROCESSES[t.owner].pid == process.pid)
                    {
                        1
                    } else {
                        3
                    },
                    name: process.name,
                };
                write_value(b, &info)?;
                Ok(1)
            } else {
                Ok(0)
            }
        },
        NETWORK_INFO => {
            write_value(a, &net::info()?)?;
            Ok(0)
        }
        ARP_INFO => {
            if let Some(entry) = net::arp_entry(a as usize)? {
                write_value(b, &entry)?;
                Ok(1)
            } else {
                Ok(0)
            }
        }
        PING => {
            let destination = u32::try_from(a).map_err(|_| INVALID)?.to_be_bytes();
            let pid = unsafe { PROCESSES[CURRENT].pid };
            let reply = net::ping(destination, b, pid, d)?;
            write_value(c, &reply)?;
            Ok(0)
        }
        SOCKET => {
            let pid = unsafe { PROCESSES[CURRENT].pid };
            Ok(socket::create(pid, a)? as i64)
        }
        SOCKET_BIND | SOCKET_CONNECT => {
            let peer = read_value::<SocketAddress>(b)?;
            let pid = unsafe { PROCESSES[CURRENT].pid };
            if frame.rax == SOCKET_BIND {
                socket::bind(pid, a, peer)?;
            } else {
                socket::connect(pid, a, peer, c)?;
            }
            Ok(0)
        }
        SOCKET_SEND | SOCKET_RECV => {
            let mut request = read_value::<SocketIo>(b)?;
            let length = usize::try_from(request.length).map_err(|_| TOO_LARGE)?;
            let mut data = [0; SOCKET_BUFFER];
            let data = data.get_mut(..length).ok_or(TOO_LARGE)?;
            let pid = unsafe { PROCESSES[CURRENT].pid };
            if frame.rax == SOCKET_SEND {
                unsafe {
                    PROCESSES[CURRENT].space.read(request.buffer, data)?;
                }
                Ok(socket::send(pid, a, request.peer, data, request.timeout_ms)? as i64)
            } else {
                unsafe {
                    let space = &PROCESSES[CURRENT].space;
                    space.check_write(b, size_of::<SocketIo>())?;
                    space.check_write(request.buffer, length)?;
                }
                let (length, peer) = socket::recv(pid, a, data, request.timeout_ms)?;
                unsafe {
                    PROCESSES[CURRENT]
                        .space
                        .write(request.buffer, &data[..length])?;
                }
                request.peer = peer;
                request.length = length as u64;
                write_value(b, &request)?;
                Ok(length as i64)
            }
        }
        SOCKET_CLOSE => {
            let pid = unsafe { PROCESSES[CURRENT].pid };
            socket::close(pid, a, b)?;
            Ok(0)
        }
        SOCKET_LISTEN => {
            let pid = unsafe { PROCESSES[CURRENT].pid };
            socket::listen(pid, a, b)?;
            Ok(0)
        }
        SOCKET_ACCEPT | SOCKET_LOCAL => {
            unsafe {
                PROCESSES[CURRENT]
                    .space
                    .check_write(b, size_of::<SocketAddress>())?;
            }
            let pid = unsafe { PROCESSES[CURRENT].pid };
            if frame.rax == SOCKET_ACCEPT {
                let (handle, peer) = socket::accept(pid, a)?;
                write_value(b, &peer)?;
                Ok(handle as i64)
            } else {
                write_value(b, &socket::local(pid, a)?)?;
                Ok(0)
            }
        }
        _ => Err(INVALID),
    }
}

fn schedule() -> *const Frame {
    unsafe {
        charge_cpu();
        let next = loop {
            let now = crate::clock::millis();
            for task in TASKS.iter_mut() {
                if task.state == State::Blocked
                    && descriptor::ready(&PROCESSES[task.owner].fds, task.io_fd, task.io_write)
                {
                    task.state = State::Ready;
                }
                if matches!(task.state, State::Sleeping | State::Futex)
                    && task.deadline != 0
                    && now >= task.deadline
                {
                    if task.state == State::Futex {
                        task.frame.rax = TIMED_OUT as u64;
                    }
                    task.state = State::Ready;
                    task.deadline = 0;
                }
            }
            if let Some(next) = (1..=MAX_TASKS)
                .map(|offset| (CURRENT_TASK + offset) % MAX_TASKS)
                .find(|&index| {
                    TASKS[index].state == State::Ready
                        && groups::ready(
                            PROCESSES[TASKS[index].owner].space.group,
                            crate::clock::micros(),
                        )
                })
            {
                break next;
            }
            net::poll();
            arch::idle();
        };
        CURRENT_TASK = next;
        CURRENT = TASKS[next].owner;
        TASKS[next].state = State::Running;
        PROCESSES[CURRENT].space.activate();
        arch::kernel_stack(ptr::addr_of!(STACKS.0[next]) as u64 + KERNEL_STACK as u64);
        // Task stacks and shared process resources have distinct owners. Flush
        // translations after stack unmapping, and never free the active root.
        for (index, task) in TASKS.iter_mut().enumerate() {
            if index != next && task.state == State::Zombie {
                if task.stack != 0 {
                    for page in 0..STACK_PAGES {
                        PROCESSES[task.owner]
                            .space
                            .unmap(task.stack + page * PAGE_SIZE as u64);
                    }
                    task.stack = 0;
                }
                if task.reap && !task.leader || PROCESSES[task.owner].reap {
                    groups::task(PROCESSES[task.owner].space.group, false)
                        .expect("release task quota");
                    *task = Task::EMPTY;
                }
            }
        }
        for (index, process) in PROCESSES.iter_mut().enumerate() {
            if index != CURRENT && process.state == State::Zombie && process.reap {
                let group = process.space.group;
                process.space.destroy();
                groups::transfer(group, 0, 0, 0, 1).expect("release process quota");
                *process = Process::EMPTY;
            }
        }
        PROCESSES[CURRENT].space.activate();
        RUN_START = Some(crate::clock::micros());
        ptr::addr_of!(TASKS[next].frame)
    }
}

unsafe fn charge_cpu() {
    if let Some(start) = RUN_START.take() {
        groups::charge(
            PROCESSES[CURRENT].space.group,
            start,
            crate::clock::micros(),
        );
    }
}
#[no_mangle]
extern "C" fn handle_trap(frame: &Frame) -> *const Frame {
    if frame.vector == 32 {
        arch::timer_ack();
        if frame.cs & 3 == 0 {
            return frame;
        }
    }
    if frame.cs & 3 != 3 {
        panic!(
            "kernel exception {} at {:#x}, error={:#x}, cr2={:#x}",
            frame.vector,
            frame.rip,
            frame.error,
            arch::fault_address()
        );
    }
    unsafe {
        TASKS[CURRENT_TASK].frame = *frame;
        charge_cpu();
        RUN_START = Some(crate::clock::micros());
    }
    net::poll();
    if frame.vector == 128 {
        let result = syscall(frame).unwrap_or_else(|error| error);
        unsafe {
            let task = &mut TASKS[CURRENT_TASK];
            if result == WOULD_BLOCK && matches!(frame.rax, WRITE | FD_WRITE | FD_READ) {
                task.state = State::Blocked;
                task.io_fd = if frame.rax == WRITE { 1 } else { frame.rdi };
                task.io_write = matches!(frame.rax, WRITE | FD_WRITE);
                // Retry the two-byte int 0x80 instruction with its original registers.
                task.frame.rip -= 2;
            } else {
                task.frame.rax = result as u64;
            }
        }
    } else if frame.vector != 32 {
        unsafe {
            log!(
                "minik: pid {} fault {} at {:#x}, address={:#x}; terminated\n",
                PROCESSES[CURRENT].pid,
                frame.vector,
                frame.rip,
                arch::fault_address()
            );
        }
        finish(128 + frame.vector as i64);
    }
    unsafe {
        if TASKS[CURRENT_TASK].state == State::Running {
            TASKS[CURRENT_TASK].state = State::Ready;
        }
    }
    schedule()
}

pub fn start() -> ! {
    let pid = spawn("/bin/init", 0).expect("load /bin/init");
    log!("minik: starting init pid={} in ring 3\n", pid);
    arch::timer_init();
    unsafe { arch::enter_user(schedule()) }
}
