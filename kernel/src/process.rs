use core::{mem::size_of, ptr, slice, str};
use minik_abi::*;

use crate::{
    arch::{self, Frame},
    descriptor, fs, log,
    memory::{self, AddressSpace},
    net, socket,
};

const MAX_PROCESSES: usize = 16;
const KERNEL_STACK: usize = 32 * 1024;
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
}

struct Process {
    pid: u64,
    parent: u64,
    state: State,
    waiting: u64,
    code: i64,
    reap: bool,
    orphan: bool,
    name: [u8; 32],
    args: [u8; MAX_ARGS],
    args_len: usize,
    heap: u64,
    space: AddressSpace,
    frame: Frame,
    fds: descriptor::Table,
    io_fd: u64,
    io_write: bool,
}

impl Process {
    const EMPTY: Self = Self {
        pid: 0,
        parent: 0,
        state: State::Free,
        waiting: 0,
        code: 0,
        reap: false,
        orphan: false,
        name: [0; 32],
        args: [0; MAX_ARGS],
        args_len: 0,
        heap: HEAP_START,
        space: AddressSpace::EMPTY,
        frame: Frame::EMPTY,
        fds: descriptor::EMPTY,
        io_fd: 0,
        io_write: false,
    };
}

#[repr(align(16))]
struct Stacks([[u8; KERNEL_STACK]; MAX_PROCESSES]);

static mut STACKS: Stacks = Stacks([[0; KERNEL_STACK]; MAX_PROCESSES]);
static mut PROCESSES: [Process; MAX_PROCESSES] = [const { Process::EMPTY }; MAX_PROCESSES];
static mut CURRENT: usize = MAX_PROCESSES - 1;
static mut NEXT_PID: u64 = 1;

fn field<const N: usize>(data: &[u8], offset: usize) -> Result<[u8; N], i64> {
    data.get(offset..offset.checked_add(N).ok_or(INVALID)?)
        .ok_or(INVALID)?
        .try_into()
        .map_err(|_| INVALID)
}

fn elf_load(space: &mut AddressSpace, data: &[u8]) -> Result<u64, i64> {
    if data.get(..7) != Some(b"\x7fELF\x02\x01\x01")
        || u16::from_le_bytes(field(data, 16)?) != 2
        || u16::from_le_bytes(field(data, 18)?) != 62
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
    let mut valid_entry = false;
    for index in 0..count {
        let header = offset.checked_add(index * 56).ok_or(INVALID)?;
        let header = data
            .get(header..header.checked_add(56).ok_or(INVALID)?)
            .ok_or(INVALID)?;
        if u32::from_le_bytes(field(header, 0)?) != 1 {
            continue;
        }
        let flags = u32::from_le_bytes(field(header, 4)?);
        let file_offset = u64::from_le_bytes(field(header, 8)?);
        let address = u64::from_le_bytes(field(header, 16)?);
        let file_size = u64::from_le_bytes(field(header, 32)?);
        let mem_size = u64::from_le_bytes(field(header, 40)?);
        if file_size > mem_size
            || flags & 3 == 3
            || address < 0x400000
            || address.checked_add(mem_size).ok_or(INVALID)? > 0x1000000
        {
            return Err(INVALID);
        }
        let contents = data
            .get(file_offset as usize..file_offset.checked_add(file_size).ok_or(INVALID)? as usize)
            .ok_or(INVALID)?;
        if mem_size == 0 {
            continue;
        }
        let first = address & !0xfff;
        let last = (address + mem_size).div_ceil(PAGE_SIZE as u64) * PAGE_SIZE as u64;
        for page in (first..last).step_by(PAGE_SIZE) {
            space.map(page, flags & 2 != 0, flags & 1 != 0)?;
        }
        let mut copied = 0;
        while copied < contents.len() {
            let destination = address + copied as u64;
            let chunk = (PAGE_SIZE - destination as usize % PAGE_SIZE).min(contents.len() - copied);
            unsafe {
                ptr::copy_nonoverlapping(
                    contents.as_ptr().add(copied),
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
        let mut fds = if parent == 0 {
            descriptor::initial()?
        } else {
            let source = PROCESSES
                .iter()
                .find(|p| p.pid == parent && p.state != State::Free)
                .ok_or(NO_PROCESS)?;
            descriptor::inherit(&source.fds, stdio)?
        };
        let process = &mut PROCESSES[index];
        let loaded = process
            .space
            .create()
            .and_then(|()| elf_load(&mut process.space, executable));
        let entry = match loaded {
            Ok(entry) => entry,
            Err(error) => {
                process.space.destroy();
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
        process.frame.rip = entry;
        process.frame.rsp = STACK_TOP - 8;
        process.state = State::Ready;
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
        let mut reap = PROCESSES[CURRENT].orphan;
        let parent = PROCESSES[CURRENT].parent;
        for process in PROCESSES.iter_mut() {
            if process.pid == parent && process.state == State::Waiting && process.waiting == pid {
                process.frame.rax = code as u64;
                process.state = State::Ready;
                reap = true;
            }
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
            if PROCESSES[index].state == State::Zombie {
                PROCESSES[index].reap = true;
                Ok(PROCESSES[index].code)
            } else {
                PROCESSES[CURRENT].state = State::Waiting;
                PROCESSES[CURRENT].waiting = a;
                Ok(0)
            }
        },
        YIELD => Ok(0),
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
                process
                    .space
                    .map(page, true, false)
                    .expect("preflighted heap mapping");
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
            if crate::storage::info().mounted != 0 {
                crate::storage::flush()?;
            }
            log!("minik: halted\n");
            arch::poweroff()
        }
        STORAGE_INFO => {
            write_value(a, &crate::storage::info())?;
            Ok(0)
        }
        STORAGE_FLUSH => {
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
                    state: match process.state {
                        State::Ready => 1,
                        State::Running => 2,
                        State::Waiting => 3,
                        State::Blocked => 3,
                        State::Zombie => 4,
                        State::Free => unreachable!(),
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
        _ => Err(INVALID),
    }
}

fn schedule() -> *const Frame {
    unsafe {
        let next = loop {
            for process in PROCESSES.iter_mut() {
                if process.state == State::Blocked
                    && descriptor::ready(&process.fds, process.io_fd, process.io_write)
                {
                    process.state = State::Ready;
                }
            }
            if let Some(next) = (1..=MAX_PROCESSES)
                .map(|offset| (CURRENT + offset) % MAX_PROCESSES)
                .find(|&index| PROCESSES[index].state == State::Ready)
            {
                break next;
            }
            // Hardware interrupts are masked: only idle console/network polling remains.
            net::poll();
            core::hint::spin_loop();
        };
        CURRENT = next;
        PROCESSES[next].state = State::Running;
        PROCESSES[next].space.activate();
        arch::kernel_stack(ptr::addr_of!(STACKS.0[next]) as u64 + KERNEL_STACK as u64);
        // Reclaim only after switching away from the dead process's page tables.
        for (index, process) in PROCESSES.iter_mut().enumerate() {
            if index != next && process.state == State::Zombie && process.reap {
                process.space.destroy();
                *process = Process::EMPTY;
            }
        }
        ptr::addr_of!(PROCESSES[next].frame)
    }
}

#[no_mangle]
extern "C" fn handle_trap(frame: &Frame) -> *const Frame {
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
        PROCESSES[CURRENT].frame = *frame;
    }
    net::poll();
    if frame.vector == 128 {
        let result = syscall(frame).unwrap_or_else(|error| error);
        unsafe {
            let process = &mut PROCESSES[CURRENT];
            if result == WOULD_BLOCK && matches!(frame.rax, WRITE | FD_WRITE | FD_READ) {
                process.state = State::Blocked;
                process.io_fd = if frame.rax == WRITE { 1 } else { frame.rdi };
                process.io_write = frame.rax != FD_READ;
                // Retry the two-byte int 0x80 instruction with its original registers.
                process.frame.rip -= 2;
            } else {
                process.frame.rax = result as u64;
            }
        }
    } else {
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
        if PROCESSES[CURRENT].state == State::Running {
            PROCESSES[CURRENT].state = State::Ready;
        }
    }
    schedule()
}

pub fn start() -> ! {
    let pid = spawn("/bin/init", 0).expect("load /bin/init");
    log!("minik: starting init pid={} in ring 3\n", pid);
    unsafe { arch::enter_user(schedule()) }
}
