//! Deliberately small Linux x86-64 personality, never selected from ELF OSABI.
use super::*;
use crate::clock;

mod random;

const ENOSYS: i64 = -1001;
const EFAULT: i64 = -1002;
const ENAMETOOLONG: i64 = -1003;
const EINVAL: i64 = -1004;
const ENOTTY: i64 = -1005;
const EPERM: i64 = -1006;
const ESPIPE: i64 = -1007;
const EIO: i64 = -1008;
const EOVERFLOW: i64 = -1009;
const ESRCH: i64 = -1010;

// Linux dispatch holds the kernel gate, including initialization of this UTC anchor.
static mut REALTIME_BASE: Option<(u64, u64)> = None;

pub(super) struct Image {
    pub entry: u64,
    pub phdr: u64,
    pub phnum: u64,
    pub stack_pages: u64,
}

fn pointer_error(error: i64) -> i64 {
    if error == INVALID {
        EFAULT
    } else {
        error
    }
}

pub(super) fn errno(error: i64) -> i64 {
    if error >= 0 {
        return error;
    }
    match error {
        ENOSYS | UNAVAILABLE => -38,
        EFAULT => -14,
        ENAMETOOLONG => -36,
        EINVAL | INVALID => -22,
        ENOTTY => -25,
        EPERM => -1,
        ESPIPE => -29,
        EIO => -5,
        EOVERFLOW => -75,
        ESRCH => -3,
        NOT_FOUND => -2,
        NO_MEMORY => -12,
        TOO_LARGE => -27,
        NOT_DIR => -20,
        IS_DIR => -21,
        EXISTS => -17,
        READ_ONLY => -30,
        BAD_FD => -9,
        BROKEN_PIPE => -32,
        NO_FDS => -24,
        WOULD_BLOCK => -11,
        INTERRUPTED => -4,
        TIMED_OUT => -110,
        PERMISSION => -13,
        QUOTA => -122,
        DISK_FULL => -28,
        _ => {
            log!("minik: Linux I/O error {} mapped to EIO\n", error);
            -5
        }
    }
}

pub(super) fn io_frame(mut frame: Frame) -> Frame {
    if matches!(frame.rax, 0 | 1 | 3 | 20) {
        frame.rdi = frame.rdi as u32 as u64;
    }
    frame.rax = match frame.rax {
        0 => FD_READ,
        1 => FD_WRITE,
        2 => FD_OPEN,
        3 => FD_CLOSE,
        20 => FD_WRITE,
        _ => u64::MAX,
    };
    frame
}

pub(super) async fn syscall(frame: Frame) -> Result<i64, i64> {
    if frame.vector != 129 {
        return Err(ENOSYS); // int80 is the i386 ABI, not Linux x86-64.
    }
    match frame.rax {
        318 => return random::read(frame.rdi, frame.rsi, frame.rdx as u32).await,
        0 | 1 => {
            descriptor::check_access(
                unsafe { &PROCESSES[current()].fds },
                frame.rdi as u32 as u64,
                if frame.rax == 0 {
                    OPEN_READ
                } else {
                    OPEN_WRITE
                },
            )?;
            if frame
                .rsi
                .checked_add(frame.rdx)
                .is_none_or(|end| end > memory::USER_LIMIT)
            {
                return Err(EFAULT);
            }
            return io(frame).await;
        }
        2 => {
            // Only O_RDONLY. Unsupported flags must not silently lose semantics.
            if frame.rsi as u32 != 0 {
                return Err(ENOSYS);
            }
            return open_at(-100, frame.rdi, 0).await;
        }
        3 => {
            let fd = frame.rdi as u32 as u64;
            unsafe {
                descriptor::close(&mut PROCESSES[current()].fds, fd)?;
                PROCESSES[current()].linux_cloexec &= !(1u64 << fd);
            }
            return Ok(0);
        }
        5 => return stat_fd(frame.rdi as u32 as u64, frame.rsi).await,
        63 => {
            write_value(frame.rdi, &crate::linux::uname()).map_err(pointer_error)?;
            return Ok(0);
        }
        110 => return Ok(unsafe { visible_parent(&PROCESSES[current()]) } as i64),
        72 => {
            let fd = frame.rdi as u32 as u64;
            descriptor::flags(unsafe { &PROCESSES[current()].fds }, fd, None)?;
            match frame.rsi as u32 {
                1 => return Ok(((unsafe { PROCESSES[current()].linux_cloexec } >> fd) & 1) as i64),
                2 => {
                    if frame.rdx as u32 & !1 != 0 {
                        return Err(EINVAL);
                    }
                    unsafe {
                        PROCESSES[current()].linux_cloexec = (PROCESSES[current()].linux_cloexec
                            & !(1 << fd))
                            | ((frame.rdx as u32 as u64 & 1) << fd);
                    }
                    return Ok(0);
                }
                3 => {
                    let status = descriptor::status(unsafe { &PROCESSES[current()].fds }, fd)?;
                    let access = match status.access {
                        OPEN_READ => 0,
                        OPEN_WRITE => 1,
                        value if value == OPEN_READ | OPEN_WRITE => 2,
                        _ => return Err(ENOSYS),
                    };
                    return Ok(access
                        | if status.append { 0x400 } else { 0 }
                        | if status.nonblocking { 0x800 } else { 0 });
                }
                _ => return Err(ENOSYS),
            }
        }
        17 => {
            if (frame.r10 as i64) < 0 {
                return Err(EINVAL);
            }
            let file = descriptor::regular_file(
                unsafe { PROCESSES[current()].fds },
                frame.rdi as u32 as u64,
            )
            .map_err(|error| if error == INVALID { ESPIPE } else { error })?;
            let count = frame.rdx.min(0x7ffff000).min(FILE_CAPACITY as u64) as usize;
            unsafe {
                PROCESSES[current()]
                    .space
                    .check_write(frame.rsi, count)
                    .map_err(pointer_error)?;
            }
            let mut bytes = [0; FILE_CAPACITY];
            let read = file
                .read_at(frame.r10 as usize, &mut bytes[..count])
                .await?;
            unsafe {
                PROCESSES[current()]
                    .space
                    .write(frame.rsi, &bytes[..read])
                    .map_err(pointer_error)?;
            }
            return Ok(read as i64);
        }
        21 => {
            if frame.rsi as u32 & !7 != 0 {
                return Err(EINVAL);
            }
            let mut raw = [0; MAX_PATH];
            let text = path(frame.rdi, &mut raw)?;
            let mut resolved = [0; MAX_PATH];
            let text = resolve_at(-100, text, &mut resolved).await?;
            let stat = fs::stat(text).await?;
            crate::access::check(&stat, frame.rsi as u32 as u64)?;
            return Ok(0);
        }
        9 => {
            if frame.r10 as u32 & 0x20 == 0 {
                return file_map(frame).await;
            }
            if !matches!(frame.r10 as u32, 0x22 | 0x32) || frame.r9 != 0 {
                return Err(ENOSYS);
            }
            let length = page_length(frame.rsi)?;
            let protection = protection(frame.rdx)?;
            let space = unsafe { &mut PROCESSES[current()].space };
            return if frame.r10 as u32 & 0x10 != 0 {
                space
                    .linux_map_at(frame.rdi, length, protection, true)
                    .map(|address| address as i64)
            } else {
                space
                    .linux_map(length, protection)
                    .map(|address| address as i64)
            };
        }
        10 => {
            if frame.rdi % PAGE_SIZE as u64 != 0 {
                return Err(EINVAL);
            }
            if frame.rsi == 0 {
                return Ok(0);
            }
            let length = page_length(frame.rsi)?;
            let protection = protection(frame.rdx)?;
            let result = unsafe {
                PROCESSES[current()]
                    .space
                    .linux_protect(frame.rdi, length, protection)
            };
            if let Err(error) = result {
                crate::log!(
                    "minik: Linux mprotect addr={:#x} len={} prot={:#x} result={}\n",
                    frame.rdi,
                    frame.rsi,
                    frame.rdx,
                    errno(error)
                );
            }
            result?;
            return Ok(0);
        }
        11 => {
            let length = page_length(frame.rsi)?;
            unsafe {
                PROCESSES[current()].space.linux_unmap(frame.rdi, length)?;
            }
            return Ok(0);
        }
        12 => return Ok(brk(frame.rdi) as i64),
        16 => {
            if frame.rsi as u32 != 0x5413 {
                return Err(ENOSYS);
            }
            let fds = unsafe { PROCESSES[current()].fds };
            if !descriptor::console(&fds, frame.rdi as u32 as u64)?
                && descriptor::pty_index(&fds, frame.rdi as u32 as u64).is_err()
            {
                return Err(ENOTTY);
            }
            unsafe {
                PROCESSES[current()]
                    .space
                    .check_write(frame.rdx, size_of::<WinSize>())
                    .map_err(pointer_error)?;
            }
            let size = match descriptor::pty_index(&fds, frame.rdi as u32 as u64) {
                Ok((index, _)) => crate::pty::size(index),
                Err(_) if graphical_console() => return Err(ENOSYS),
                Err(_) => crate::native_console::size()?,
            };
            write_value(frame.rdx, &size).map_err(pointer_error)?;
            return Ok(0);
        }
        20 => return writev(frame).await,
        96 => {
            let space = unsafe { &mut PROCESSES[current()].space };
            if frame.rdi != 0 {
                space.check_write(frame.rdi, 16).map_err(pointer_error)?;
            }
            if frame.rsi != 0 {
                space.check_write(frame.rsi, 8).map_err(pointer_error)?;
            }
            if frame.rdi != 0 {
                let micros = time_micros(true)?;
                write_value(
                    frame.rdi,
                    &[(micros / 1_000_000) as i64, (micros % 1_000_000) as i64],
                )?;
            }
            if frame.rsi != 0 {
                write_value(frame.rsi, &[0i32, 0])?;
            }
            return Ok(0);
        }
        228 | 229 => {
            let realtime = match frame.rdi as u32 as i32 {
                0 => true,
                1 => false,
                _ => return Err(EINVAL),
            };
            if frame.rax == 229 && frame.rsi == 0 {
                return Ok(0);
            }
            unsafe {
                PROCESSES[current()]
                    .space
                    .check_write(frame.rsi, 16)
                    .map_err(pointer_error)?;
            }
            let value = if frame.rax == 229 {
                [0i64, 1000]
            } else {
                let micros = time_micros(realtime)?;
                [
                    (micros / 1_000_000) as i64,
                    ((micros % 1_000_000) * 1000) as i64,
                ]
            };
            write_value(frame.rsi, &value)?;
            return Ok(0);
        }
        158 => {
            match frame.rdi as u32 {
                0x1002 => {
                    if frame.rsi >= memory::USER_LIMIT {
                        return Err(EPERM);
                    }
                    unsafe {
                        TASKS[current_task()].fs_base = frame.rsi;
                    }
                }
                0x1003 => {
                    unsafe {
                        PROCESSES[current()]
                            .space
                            .check_write(frame.rsi, 8)
                            .map_err(pointer_error)?;
                    }
                    write_value(frame.rsi, &unsafe { TASKS[current_task()].fs_base })?;
                }
                _ => return Err(ENOSYS),
            }
            return Ok(0);
        }
        186 => return Ok(unsafe { PROCESSES[current()].pid } as i64),
        202 => return futex(frame),
        218 => {
            unsafe {
                TASKS[current_task()].clear_tid = frame.rdi;
            }
            return Ok(unsafe { PROCESSES[current()].pid } as i64);
        }
        257 => {
            let flags = frame.rdx as u32;
            if flags & !0x80000 != 0 {
                return Err(ENOSYS);
            }
            return open_at(frame.rdi as u32 as i32, frame.rsi, flags).await;
        }
        262 => {
            if frame.r10 as u32 & !0x1000 != 0 {
                return Err(EINVAL);
            }
            let mut raw = [0; MAX_PATH];
            let text = path(frame.rsi, &mut raw)?;
            if text.is_empty() && frame.r10 as u32 & 0x1000 != 0 {
                if frame.rdi as u32 as i32 == -100 {
                    return write_stat(frame.rdx, fs::stat_node(cwd()).await?).await;
                }
                return stat_fd(frame.rdi as u32 as u64, frame.rdx).await;
            }
            let mut resolved = [0; MAX_PATH];
            let text = resolve_at(frame.rdi as u32 as i32, text, &mut resolved).await?;
            return write_stat(frame.rdx, fs::stat(text).await?).await;
        }
        302 => {
            let resource = frame.rsi as u32;
            if resource >= 16 {
                return Err(EINVAL);
            }
            let pid = frame.rdi as u32 as i32;
            if pid < 0 {
                return Err(ESRCH);
            }
            let limit = unsafe {
                let caller = &PROCESSES[current()];
                let pid = if pid == 0 { caller.pid } else { pid as u64 };
                let target = PROCESSES
                    .iter()
                    .find(|process| {
                        process.state != State::Free && process.pid == pid && visible(process)
                    })
                    .ok_or(ESRCH)?;
                if caller.identity.uid != 0
                    && (caller.identity.uid != target.identity.uid
                        || caller.identity.gid != target.identity.gid)
                {
                    return Err(EPERM);
                }
                match resource {
                    3 => STACK_PAGES * PAGE_SIZE as u64,
                    7 => MAX_FDS as u64,
                    _ => return Err(ENOSYS),
                }
            };
            if frame.rdx != 0 {
                return Err(ENOSYS);
            }
            if frame.r10 != 0 {
                unsafe {
                    PROCESSES[current()]
                        .space
                        .check_write(frame.r10, 16)
                        .map_err(pointer_error)?;
                }
                write_value(frame.r10, &[limit, limit])?;
            }
            return Ok(0);
        }
        39 => return Ok(unsafe { PROCESSES[current()].pid } as i64),
        102 | 107 => return Ok(identity().uid as i64),
        104 | 108 => return Ok(identity().gid as i64),
        _ => {
            log!("minik: Linux syscall {} unsupported\n", frame.rax);
            return Err(ENOSYS);
        }
    }
}

fn futex_value(address: u64, writable: bool) -> Result<u32, i64> {
    unsafe {
        let space = &mut PROCESSES[current()].space;
        if writable {
            space.check_write(address, 4)?;
        } else {
            space.read_pages(address, &mut [0; 4])?;
        }
        let physical = space.translate(address, writable)?;
        Ok(
            (*memory::direct(physical).cast::<core::sync::atomic::AtomicU32>())
                .load(core::sync::atomic::Ordering::SeqCst),
        )
    }
}

fn futex_park(address: u64, deadline: u64) {
    unsafe {
        let task = &mut TASKS[current_task()];
        task.futex = address;
        task.deadline = deadline;
        task.state = State::Futex;
    }
}

fn futex_wake(owner: usize, address: u64, limit: u64) -> i64 {
    let mut count = 0;
    unsafe {
        for task in TASKS.iter_mut() {
            if count < limit
                && task.owner == owner
                && task.state == State::Futex
                && task.futex == address
            {
                task.state = State::Ready;
                task.deadline = 0;
                task.futex = 0;
                count += 1;
            }
        }
    }
    count as i64
}

fn futex(frame: Frame) -> Result<i64, i64> {
    let operation = frame.rsi as u32;
    if !matches!(operation, 0x80 | 0x81) {
        return Err(ENOSYS);
    }
    let address = frame.rdi;
    if address % 4 != 0 {
        return Err(EINVAL);
    }
    if address
        .checked_add(4)
        .is_none_or(|end| end > memory::USER_LIMIT)
    {
        return Err(EFAULT);
    }
    if operation == 0x81 {
        // A private key is (address space, VA), not a pinned/read user page.
        // Legacy Linux FUTEX_WAKE wakes one matching waiter even for count<=0.
        let count = (frame.rdx as u32 as i32).max(1) as u64;
        let woken = futex_wake(current(), address, count);
        log!(
            "minik: Linux private futex wake address={:#x} count={}\n",
            address,
            woken
        );
        return Ok(woken);
    }
    let timeout = if frame.r10 == 0 {
        None
    } else {
        let mut bytes = [0; 16];
        unsafe { PROCESSES[current()].space.read_pages(frame.r10, &mut bytes) }
            .map_err(pointer_error)?;
        let seconds = i64::from_le_bytes(bytes[..8].try_into().unwrap());
        let nanos = i64::from_le_bytes(bytes[8..].try_into().unwrap());
        if seconds < 0 || !(0..1_000_000_000).contains(&nanos) {
            return Err(EINVAL);
        }
        // Linux ktime saturates at signed64 nanoseconds; our scheduler uses
        // absolute milliseconds, rounded up so sub-ms waits cannot expire early.
        let duration =
            (seconds as u128 * 1_000_000_000 + nanos as u128).min(i64::MAX as u128) as u64;
        let deadline = crate::clock::micros()
            .saturating_add(1) // Cover the source clock's truncated microsecond.
            .saturating_add(duration.div_ceil(1000))
            .div_ceil(1000);
        Some((duration, deadline))
    };
    if futex_value(address, false).map_err(pointer_error)? != frame.rdx as u32 {
        return Err(WOULD_BLOCK);
    }
    if timeout.is_some_and(|(duration, _)| duration == 0) {
        return Err(TIMED_OUT);
    }
    let deadline = timeout.map_or(0, |(_, deadline)| deadline);
    futex_park(address, deadline);
    log!(
        "minik: Linux private futex queued address={:#x} deadline_ms={}\n",
        address,
        deadline
    );
    Ok(0)
}

fn page_length(length: u64) -> Result<u64, i64> {
    if length == 0 {
        return Err(EINVAL);
    }
    length
        .checked_add(PAGE_SIZE as u64 - 1)
        .map(|value| value & !(PAGE_SIZE as u64 - 1))
        .ok_or(EINVAL)
}

fn protection(value: u64) -> Result<u64, i64> {
    if value & !(VM_READ | VM_WRITE | VM_EXEC) != 0 {
        return Err(EINVAL);
    }
    if matches!(value, 0 | VM_READ) || value == VM_READ | VM_WRITE || value == VM_READ | VM_EXEC {
        Ok(value)
    } else {
        Err(ENOSYS)
    }
}

fn time_micros(realtime: bool) -> Result<u64, i64> {
    if !realtime {
        return Ok(clock::micros());
    }
    unsafe {
        let (base, anchor) = match REALTIME_BASE {
            Some(value) => value,
            None => {
                let seconds = crate::security::unix_time().map_err(|error| {
                    log!("minik: Linux UTC clock initialization failed: {}\n", error);
                    EIO
                })?;
                let base = u64::try_from(seconds)
                    .ok()
                    .and_then(|seconds| seconds.checked_mul(1_000_000))
                    .ok_or(EOVERFLOW)?;
                let value = (base, clock::micros());
                REALTIME_BASE = Some(value);
                value
            }
        };
        base.checked_add(clock::micros().saturating_sub(anchor))
            .ok_or(EOVERFLOW)
    }
}

fn brk(address: u64) -> u64 {
    unsafe {
        let process = &mut PROCESSES[current()];
        let old = process.heap;
        if address == 0 || !(HEAP_START..=HEAP_END).contains(&address) {
            return old;
        }
        let first = old.div_ceil(PAGE_SIZE as u64) * PAGE_SIZE as u64;
        let last = address.div_ceil(PAGE_SIZE as u64) * PAGE_SIZE as u64;
        let result = if last > first {
            process
                .space
                .linux_map_at(first, last - first, VM_READ | VM_WRITE, false)
                .map(|_| ())
        } else if last < first {
            process.space.linux_unmap(last, first - last)
        } else {
            Ok(())
        };
        if result.is_ok() {
            process.heap = address;
        } else if let Err(error) = result {
            log!(
                    "minik: Linux brk rejected old={:#x} requested={:#x} first={:#x} end={:#x} result={}\n",
                    old, address, first, last, errno(error)
                );
        }
        process.heap
    }
}

async fn writev(frame: Frame) -> Result<i64, i64> {
    let count = frame.rdx as u32 as i32;
    if !(0..=1024).contains(&count) {
        return Err(EINVAL);
    }
    let mut buffer = [0u8; FILE_CAPACITY];
    let mut used = 0;
    let mut total = 0u64;
    for index in 0..count as u64 {
        let address = frame.rsi.checked_add(index * 16).ok_or(EFAULT)?;
        let mut bytes = [0; 16];
        unsafe {
            PROCESSES[current()]
                .space
                .read(address, &mut bytes)
                .map_err(pointer_error)?;
        }
        let base = u64::from_le_bytes(bytes[..8].try_into().map_err(|_| EINVAL)?);
        let length = u64::from_le_bytes(bytes[8..].try_into().map_err(|_| EINVAL)?);
        total = total
            .checked_add(length)
            .filter(|&total| total <= i64::MAX as u64)
            .ok_or(EINVAL)?;
        if length != 0
            && base
                .checked_add(length)
                .is_none_or(|end| end > memory::USER_LIMIT)
        {
            return Err(EFAULT);
        }
        let copied = length.min((buffer.len() - used) as u64) as usize;
        unsafe {
            PROCESSES[current()]
                .space
                .read(base, &mut buffer[used..used + copied])
                .map_err(pointer_error)?;
        }
        used += copied;
    }
    write_buffer(frame.rdi as u32 as u64, &buffer[..used]).await
}
async fn open_at(directory: i32, address: u64, flags: u32) -> Result<i64, i64> {
    let mut raw = [0; MAX_PATH];
    let text = path(address, &mut raw)?;
    let mut resolved = [0; MAX_PATH];
    let text = resolve_at(directory, text, &mut resolved).await?;
    let mut fds = unsafe { PROCESSES[current()].fds };
    let result = descriptor::open(&mut fds, text, OPEN_READ, None).await;
    unsafe { PROCESSES[current()].fds = fds };
    let fd = result.map_err(|error| if error == IS_DIR { ENOSYS } else { error })?;
    if flags & 0x80000 != 0 {
        unsafe {
            PROCESSES[current()].linux_cloexec |= 1u64 << fd;
        }
    }
    Ok(fd)
}
async fn write_buffer(fd: u64, bytes: &[u8]) -> Result<i64, i64> {
    if unsafe { PROCESSES[current()].signals != 0 } {
        return Err(INTERRUPTED);
    }
    unsafe {
        TASKS[current_task()].io_byte = bytes.first().copied();
        descriptor::write(PROCESSES[current()].fds, fd, bytes)
            .await
            .map(|count| count as i64)
    }
}

async fn io(frame: Frame) -> Result<i64, i64> {
    let fd = frame.rdi as u32 as u64;
    let length = frame.rdx.min(0x7ffff000).min(FILE_CAPACITY as u64) as usize;
    let mut buffer = [0; FILE_CAPACITY];
    if frame.rax == 1 {
        if length != 0 {
            unsafe {
                PROCESSES[current()]
                    .space
                    .read_pages(frame.rsi, &mut buffer[..length])
            }
            .map_err(pointer_error)?;
        }
        return write_buffer(fd, &buffer[..length]).await;
    }
    if length != 0 {
        unsafe { PROCESSES[current()].space.check_write(frame.rsi, length) }
            .map_err(pointer_error)?;
    }
    if unsafe { PROCESSES[current()].signals != 0 } {
        return Err(INTERRUPTED);
    }
    let read = descriptor::read(
        unsafe { PROCESSES[current()].fds },
        fd,
        &mut buffer[..length],
    )
    .await?;
    if read != 0 {
        unsafe { PROCESSES[current()].space.write(frame.rsi, &buffer[..read]) }
            .map_err(pointer_error)?;
    }
    Ok(read as i64)
}

fn path<'a>(address: u64, bytes: &'a mut [u8; MAX_PATH]) -> Result<&'a str, i64> {
    for index in 0..bytes.len() {
        unsafe {
            PROCESSES[current()]
                .space
                .read(
                    address.checked_add(index as u64).ok_or(EFAULT)?,
                    &mut bytes[index..index + 1],
                )
                .map_err(pointer_error)?;
        }
        if bytes[index] == 0 {
            return str::from_utf8(&bytes[..index]).map_err(|_| EINVAL);
        }
    }
    Err(ENAMETOOLONG)
}
async fn resolve_at<'a>(
    fd: i32,
    text: &str,
    bytes: &'a mut [u8; MAX_PATH],
) -> Result<&'a str, i64> {
    if text.is_empty() {
        return Err(NOT_FOUND);
    }
    if !text.starts_with('/') && fd != -100 {
        descriptor::flags(unsafe { &PROCESSES[current()].fds }, fd as u32 as u64, None)?;
        return Err(NOT_DIR);
    }
    let length = fs::resolve(text, cwd(), root(), bytes).await?;
    str::from_utf8(&bytes[..length]).map_err(|_| EINVAL)
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct LinuxStat {
    dev: u64,
    ino: u64,
    links: u64,
    mode: u32,
    uid: u32,
    gid: u32,
    pad: u32,
    rdev: u64,
    size: i64,
    block_size: i64,
    blocks: i64,
    times: [i64; 6],
    reserved: [i64; 3],
}
const _: () = assert!(size_of::<LinuxStat>() == 144);
async fn write_stat(address: u64, stat: FileStat) -> Result<i64, i64> {
    let mut path = [0; MAX_PATH];
    let links = match fs::node_path(stat.node as usize, &mut path).await {
        Ok(_) => 1,
        Err(NOT_FOUND) => 0,
        Err(error) => return Err(error),
    };
    let value = LinuxStat {
        dev: 1,
        ino: stat.node,
        links,
        mode: (stat.mode as u32) | if stat.kind == 1 { 0o40000 } else { 0o100000 },
        uid: stat.uid,
        gid: stat.gid,
        size: i64::try_from(stat.size).map_err(|_| EOVERFLOW)?,
        block_size: PAGE_SIZE as i64,
        ..LinuxStat::default()
    };
    emit_stat(address, &value)
}
fn emit_stat(address: u64, value: &LinuxStat) -> Result<i64, i64> {
    unsafe {
        PROCESSES[current()]
            .space
            .check_write(address, size_of::<LinuxStat>())
            .map_err(pointer_error)?;
    }
    write_value(address, value).map_err(pointer_error)?;
    Ok(0)
}
async fn stat_fd(fd: u64, address: u64) -> Result<i64, i64> {
    use descriptor::Object;
    let status = descriptor::status(unsafe { &PROCESSES[current()].fds }, fd)?;
    let (mode, object, identity) = match status.object {
        Object::File => {
            return write_stat(
                address,
                descriptor::stat(unsafe { PROCESSES[current()].fds }, fd).await?,
            )
            .await
        }
        Object::Console => (0o20666, 0, crate::access::ROOT),
        Object::Null => return Err(ENOSYS),
        Object::Pty(index, master, identity) => {
            (0o20600, 1 + index * 2 + usize::from(master), identity)
        }
        Object::Pipe(index, identity) => (0o10600, index, identity),
        Object::Socket(index, identity) => (0o140600, index, identity),
    };
    emit_stat(
        address,
        &LinuxStat {
            dev: 2,
            ino: ((mode & 0o170000) as u64) << 32 | (object as u64 + 1),
            links: 1,
            mode,
            uid: identity.uid,
            gid: identity.gid,
            block_size: PAGE_SIZE as i64,
            ..LinuxStat::default()
        },
    )
}

async fn file_map(frame: Frame) -> Result<i64, i64> {
    fn quota_error(error: i64) -> i64 {
        if error == QUOTA {
            NO_MEMORY
        } else {
            error
        }
    }
    if !matches!(frame.r10 as u32, 2 | 0x12 | 0x802 | 0x812) {
        return Err(ENOSYS);
    }
    if frame.r9 % PAGE_SIZE as u64 != 0 || (frame.r9 as i64) < 0 || frame.rsi == 0 {
        return Err(EINVAL);
    }
    let protection = frame.rdx;
    if !matches!(protection, 0 | VM_READ)
        && protection != VM_READ | VM_WRITE
        && protection != VM_READ | VM_EXEC
    {
        return Err(ENOSYS);
    }
    let length =
        frame.rsi.checked_add(PAGE_SIZE as u64 - 1).ok_or(EINVAL)? & !(PAGE_SIZE as u64 - 1);
    let file =
        descriptor::regular_file(unsafe { PROCESSES[current()].fds }, frame.r8 as u32 as u64)
            .map_err(|error| if error == INVALID { ENOSYS } else { error })?;
    let size = file.stat().await?.size;
    let available = size.saturating_sub(frame.r9);
    let plan = unsafe {
        PROCESSES[current()].space.linux_file_plan(
            frame.rdi,
            length,
            protection,
            frame.r10 as u32 & 0x10 != 0,
            file.node,
            available,
        )?
    };
    let mut stage = unsafe {
        PROCESSES[current()]
            .space
            .linux_staging()
            .map_err(quota_error)?
    };
    const BASE: u64 = 0x40000000;
    let backed = available.min(length);
    let granule = file.read_granule() as u64;
    let scratch = if granule != PAGE_SIZE as u64 && backed != 0 {
        Some(
            stage
                .0
                .map(
                    BASE + backed.div_ceil(PAGE_SIZE as u64) * PAGE_SIZE as u64,
                    true,
                    false,
                )
                .map_err(quota_error)?,
        )
    } else {
        None
    };
    let mut offset = 0;
    let mut mapped = 0;
    while offset < backed {
        if super::cancelling() || unsafe { PROCESSES[current()].signals != 0 } {
            return Err(INTERRUPTED);
        }
        let count = (granule - (frame.r9 + offset) % granule).min(backed - offset) as usize;
        let physical = if let Some(scratch) = scratch {
            while mapped < offset + count as u64 {
                stage
                    .0
                    .map(BASE + mapped, true, false)
                    .map_err(quota_error)?;
                mapped += PAGE_SIZE as u64;
            }
            scratch
        } else {
            stage
                .0
                .map(BASE + offset, true, false)
                .map_err(quota_error)?
        };
        let bytes = unsafe { slice::from_raw_parts_mut(memory::direct(physical), count) };
        let read = file.read_at((frame.r9 + offset) as usize, bytes).await?;
        if read != count {
            return Err(EIO);
        }
        if scratch.is_some() {
            let mut copied = 0;
            while copied < count {
                let address = BASE + offset + copied as u64;
                let span = (PAGE_SIZE - address as usize % PAGE_SIZE).min(count - copied);
                let destination = stage.0.translate(address, true)?;
                unsafe {
                    core::ptr::copy_nonoverlapping(
                        bytes.as_ptr().add(copied),
                        memory::direct(destination),
                        span,
                    );
                }
                copied += span;
            }
        }
        offset += count as u64;
    }
    if super::cancelling() || unsafe { PROCESSES[current()].signals != 0 } {
        return Err(INTERRUPTED);
    }
    unsafe {
        PROCESSES[current()]
            .space
            .linux_file_commit(plan, &mut stage.0)
    }
    .map(|address| address as i64)
    .map_err(quota_error)
}

pub(super) fn stack(
    space: &mut AddressSpace,
    argv: &ArgVector,
    environment: &EnvVectorExt,
    identity: Identity,
    image: Image,
    executable: &str,
) -> Result<u64, i64> {
    argv.validate(MAX_ARGC)?;
    environment.validate(MAX_ENV_EXT)?;
    let mut cursor = STACK_TOP;
    let mut words = [0u64; MAX_ARGC + MAX_ENV_EXT + 32];
    let mut used = 1;
    words[0] = argv.count;
    for text in argv.iter() {
        cursor = cursor.checked_sub(text.len() as u64 + 1).ok_or(INVALID)?;
        space.write(cursor, text.as_bytes())?;
        space.write(cursor + text.len() as u64, &[0])?;
        words[used] = cursor;
        used += 1;
    }
    used += 1; // argv NULL
    for text in environment.iter() {
        cursor = cursor.checked_sub(text.len() as u64 + 1).ok_or(INVALID)?;
        space.write(cursor, text.as_bytes())?;
        space.write(cursor + text.len() as u64, &[0])?;
        words[used] = cursor;
        used += 1;
    }
    used += 1; // envp NULL
    cursor = cursor
        .checked_sub(executable.len() as u64 + 1)
        .ok_or(INVALID)?;
    space.write(cursor, executable.as_bytes())?;
    space.write(cursor + executable.len() as u64, &[0])?;
    let execfn = cursor;
    cursor -= 16;
    let mut random = [0; 16];
    crate::security::random(&mut random)?;
    space.write(cursor, &random)?;
    let random_address = cursor;
    for (kind, value) in [
        (3, image.phdr),
        (4, 56),
        (5, image.phnum),
        (6, PAGE_SIZE as u64), // AT_PAGESZ
        (7, 0),                // AT_BASE: standalone executable, no kernel interpreter handoff.
        (9, image.entry),
        (11, identity.uid as u64),
        (12, identity.uid as u64),
        (13, identity.gid as u64),
        (14, identity.gid as u64),
        (23, 0), // no setuid execution
        (31, execfn),
        (25, random_address),
        (0, 0),
    ] {
        words[used] = kind;
        words[used + 1] = value;
        used += 2;
    }
    let rsp = cursor.checked_sub((used * 8) as u64).ok_or(INVALID)? & !15;
    if rsp < STACK_TOP - image.stack_pages * PAGE_SIZE as u64 {
        return Err(TOO_LARGE);
    }
    for (index, word) in words[..used].iter().enumerate() {
        space.write(rsp + index as u64 * 8, &word.to_le_bytes())?;
    }
    Ok(rsp)
}
