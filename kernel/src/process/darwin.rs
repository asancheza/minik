use super::*;

type DarwinResult = Result<i64, i64>;
const BSD: u64 = 0x0200_0000;

fn errno(error: i64) -> i64 {
    match error {
        INVALID => 14,
        NOT_FOUND => 2,
        NO_MEMORY => 12,
        TOO_LARGE => 27,
        NOT_DIR => 20,
        -6 => 21,
        EXISTS => 17,
        READ_ONLY => 30,
        NO_PROCESS | NO_TASK => 3,
        WOULD_BLOCK => 35,
        -13 => 60,
        -23 => 45,
        -24 => 9,
        BROKEN_PIPE => 32,
        NO_FDS => 24,
        -41 => 11,
        BUSY => 16,
        -84 => 28,
        PERMISSION => 13,
        QUOTA => 69,
        NOT_EMPTY => 66,
        -145 => 18,
        _ => 5,
    }
}

pub(super) fn result(frame: &mut Frame, value: i64) {
    if value < 0 {
        frame.rax = value.unsigned_abs();
        frame.rflags |= 1;
    } else {
        frame.rax = value as u64;
        frame.rflags &= !1;
    }
}

pub(super) fn native_frame(mut frame: Frame) -> Frame {
    frame.rax = match frame.rax.checked_sub(BSD) {
        Some(3) => FD_READ,
        Some(4) => FD_WRITE,
        Some(5) => FD_OPEN,
        Some(6) => FD_CLOSE,
        Some(95) => FD_SYNC,
        Some(199) => FD_SEEK,
        Some(201) => FD_TRUNCATE,
        _ => u64::MAX,
    };
    frame
}

async fn native(mut frame: Frame, number: u64, args: [u64; 4]) -> DarwinResult {
    frame.rax = number;
    [frame.rdi, frame.rsi, frame.rdx, frame.r10] = args;
    super::syscall(frame).await.map_err(errno)
}

fn path_length(address: u64) -> Result<u64, i64> {
    let mut bytes = [0; MAX_PATH];
    for index in 0..=MAX_PATH {
        let mut byte = [0];
        unsafe {
            PROCESSES[current()]
                .space
                .read(address.checked_add(index as u64).ok_or(14)?, &mut byte)
                .map_err(errno)?;
        }
        if byte[0] == 0 {
            if index == 0 {
                return Err(2);
            }
            str::from_utf8(&bytes[..index]).map_err(|_| 92)?;
            return Ok(index as u64);
        }
        if index == MAX_PATH {
            return Err(63);
        }
        bytes[index] = byte[0];
    }
    unreachable!()
}

fn stat_bytes(stat: &FileStat, file_type: u16) -> [u8; 144] {
    let mut bytes = [0; 144];
    bytes[4..6].copy_from_slice(&(file_type | stat.mode as u16).to_le_bytes());
    bytes[6..8].copy_from_slice(&1u16.to_le_bytes());
    bytes[8..16].copy_from_slice(&stat.node.to_le_bytes());
    bytes[16..20].copy_from_slice(&stat.uid.to_le_bytes());
    bytes[20..24].copy_from_slice(&stat.gid.to_le_bytes());
    bytes[96..104].copy_from_slice(&stat.size.to_le_bytes());
    bytes[112..116].copy_from_slice(&4096u32.to_le_bytes());
    bytes
}

async fn stat(frame: Frame, path: bool) -> DarwinResult {
    let output = frame.rsi;
    unsafe {
        PROCESSES[current()]
            .space
            .check_write(output, 144)
            .map_err(errno)?;
    }
    let (stat, file_type) = if path {
        let len = path_length(frame.rdi)?;
        let mut buffer = [0; MAX_PATH];
        let (path, _lease) = read_path(frame.rdi, len, &mut buffer)
            .await
            .map_err(errno)?;
        let stat = fs::stat(path).await.map_err(errno)?;
        let kind = if stat.kind == 1 { 0o040000 } else { 0o100000 };
        (stat, kind)
    } else {
        let fds = unsafe { PROCESSES[current()].fds };
        match descriptor::info(&fds, frame.rdi).map_err(errno)?.class {
            descriptor::Class::File => {
                let stat = descriptor::stat(fds, frame.rdi).await.map_err(errno)?;
                let kind = if stat.kind == 1 { 0o040000 } else { 0o100000 };
                (stat, kind)
            }
            class => {
                let identity = identity();
                (
                    FileStat {
                        node: 0,
                        size: 0,
                        kind: 0,
                        uid: identity.uid,
                        gid: identity.gid,
                        mode: 0o600,
                    },
                    match class {
                        descriptor::Class::Pipe => 0o010000,
                        descriptor::Class::Socket => 0o140000,
                        _ => 0o020000,
                    },
                )
            }
        }
    };
    unsafe {
        PROCESSES[current()]
            .space
            .write(output, &stat_bytes(&stat, file_type))
            .map_err(errno)?;
    }
    Ok(0)
}

async fn open(frame: Frame) -> DarwinResult {
    let flags = frame.rsi;
    if flags & !(3 | 4 | 8 | 0x200 | 0x400) != 0 {
        return Err(45);
    }
    let access = match flags & 3 {
        0 => OPEN_READ,
        1 => OPEN_WRITE,
        2 => OPEN_READ | OPEN_WRITE,
        _ => return Err(22),
    };
    if flags & (0x200 | 0x400 | 8) != 0 && access & OPEN_WRITE == 0 {
        return Err(22);
    }
    if flags & 0x200 != 0 && frame.rdx != 0o644 {
        return Err(45);
    }
    let len = path_length(frame.rdi)?;
    let native_flags = access
        | if flags & 0x200 != 0 { OPEN_CREATE } else { 0 }
        | if flags & 0x400 != 0 { OPEN_TRUNCATE } else { 0 }
        | if flags & 8 != 0 { OPEN_APPEND } else { 0 };
    let fd = native(frame, FD_OPEN, [frame.rdi, len, native_flags, 0]).await?;
    if flags & 4 != 0 {
        unsafe {
            if let Err(error) =
                descriptor::flags(&PROCESSES[current()].fds, fd as u64, Some(FD_NONBLOCK))
            {
                descriptor::close(&mut PROCESSES[current()].fds, fd as u64)
                    .expect("close new Darwin fd");
                return Err(errno(error));
            }
        }
    }
    Ok(fd)
}

fn fcntl(frame: Frame) -> DarwinResult {
    let fds = unsafe { &PROCESSES[current()].fds };
    let info = descriptor::info(fds, frame.rdi).map_err(errno)?;
    let access = match info.flags & (OPEN_READ | OPEN_WRITE) {
        OPEN_READ => 0,
        OPEN_WRITE => 1,
        _ => 2,
    };
    let flags = access
        | if info.nonblocking { 4 } else { 0 }
        | if info.flags & OPEN_APPEND != 0 { 8 } else { 0 };
    match frame.rsi {
        1 => Ok(0),
        3 => Ok(flags),
        4 => {
            if frame.rdx & !(3 | 4 | 8) != 0 || (frame.rdx ^ flags as u64) & 8 != 0 {
                return Err(45);
            }
            descriptor::flags(
                fds,
                frame.rdi,
                Some(if frame.rdx & 4 != 0 { FD_NONBLOCK } else { 0 }),
            )
            .map_err(errno)?;
            Ok(0)
        }
        _ => Err(45),
    }
}

fn page_length(length: u64) -> Result<u64, i64> {
    if length == 0 {
        return Err(22);
    }
    length
        .checked_add(PAGE_SIZE as u64 - 1)
        .map(|n| n & !(PAGE_SIZE as u64 - 1))
        .ok_or(12)
}

async fn getattrlist(frame: Frame) -> DarwinResult {
    let attributes: [u8; 24] = read_value(frame.rsi).map_err(errno)?;
    if attributes[..4] != [5, 0, 0, 0]
        || u32::from_le_bytes(attributes[4..8].try_into().unwrap()) != 0x0800_0000
        || attributes[8..].iter().any(|&byte| byte != 0)
        || frame.r8 & !1 != 0
    {
        return Err(45);
    }
    let len = path_length(frame.rdi)?;
    let mut path_buffer = [0; MAX_PATH];
    let (path, _lease) = read_path(frame.rdi, len, &mut path_buffer)
        .await
        .map_err(errno)?;
    let node = fs::stat(path).await.map_err(errno)?.node as usize;
    let mut output = [0; MAX_PATH + 13];
    let mut visible = [0; MAX_PATH];
    let len = visible_path_in_namespace(node, &mut visible)
        .await
        .map_err(errno)?;
    let size = len + 13;
    if frame.r10 < size as u64 {
        return Err(34);
    }
    output[..4].copy_from_slice(&(size as u32).to_le_bytes());
    output[4..8].copy_from_slice(&8i32.to_le_bytes());
    output[8..12].copy_from_slice(&((len + 1) as u32).to_le_bytes());
    output[12..12 + len].copy_from_slice(&visible[..len]);
    unsafe {
        PROCESSES[current()]
            .space
            .write(frame.rdx, &output[..size])
            .map_err(errno)?;
    }
    Ok(0)
}

// Release future-construction temporaries before polling on the 64 KiB dispatch stack.
#[inline(never)]
pub(super) fn install(index: usize, frame: Frame) {
    if let Err(error) = install_checked(index, frame) {
        crate::jobs::install(index, core::future::ready(Err(error)));
    }
}

fn install_checked(index: usize, frame: Frame) -> Result<(), i64> {
    let a = frame.rdi;
    let b = frame.rsi;
    let c = frame.rdx;
    let d = frame.r10;
    let result = match frame.rax.checked_sub(BSD) {
        Some(3 | 4) => {
            descriptor::check_access(
                unsafe { &PROCESSES[current()].fds },
                a,
                if frame.rax == BSD + 3 {
                    OPEN_READ
                } else {
                    OPEN_WRITE
                },
            )
            .map_err(|_| 9)?;
            return Ok(crate::jobs::install(
                index,
                native(
                    frame,
                    if frame.rax == BSD + 3 {
                        FD_READ
                    } else {
                        FD_WRITE
                    },
                    [a, b, c, 0],
                ),
            ));
        }
        Some(5) => return Ok(crate::jobs::install(index, open(frame))),
        Some(6) => {
            return Ok(crate::jobs::install(
                index,
                native(frame, FD_CLOSE, [a, 0, 0, 0]),
            ));
        }
        Some(10 | 12 | 15) => {
            let len = path_length(a)?;
            let number = match frame.rax - BSD {
                10 => UNLINK,
                12 => CHDIR,
                _ => CHMOD,
            };
            if number == CHMOD && b & !0o777 != 0 {
                return Err(22);
            }
            return Ok(crate::jobs::install(
                index,
                native(
                    frame,
                    number,
                    [a, len, if number == CHMOD { b } else { 0 }, 0],
                ),
            ));
        }
        Some(20) => Ok(unsafe { PROCESSES[current()].pid as i64 }),
        Some(24 | 25) => Ok(i64::from(identity().uid)),
        Some(43 | 47) => Ok(i64::from(identity().gid)),
        Some(39) => Ok(unsafe { visible_parent(&PROCESSES[current()]) as i64 }),
        Some(33) => return Ok(crate::jobs::install(index, access(frame))),
        Some(41) => unsafe { descriptor::dup(&mut PROCESSES[current()].fds, a).map_err(errno) },
        Some(42) => unsafe {
            let pair = descriptor::pipe(&mut PROCESSES[current()].fds).map_err(errno)?;
            TASKS[current_task()].frame.rdx = pair[1];
            Ok(pair[0] as i64)
        },
        Some(73 | 74) => {
            let pages = page_length(b)? / PAGE_SIZE as u64;
            if frame.rax == BSD + 74 && c & !7 != 0 {
                return Err(22);
            }
            if frame.rax == BSD + 74 && c & (VM_WRITE | VM_EXEC) == VM_WRITE | VM_EXEC {
                return Err(13);
            }
            if frame.rax == BSD + 74 && c & VM_READ == 0 {
                return Err(45);
            }
            return Ok(crate::jobs::install(index, async move {
                native(
                    frame,
                    if frame.rax == BSD + 73 {
                        VM_UNMAP
                    } else {
                        VM_PROTECT
                    },
                    [a, pages, if frame.rax == BSD + 73 { 0 } else { c }, 0],
                )
                .await
                .map_err(|error| if error == 14 { 22 } else { error })
            }));
        }
        Some(90) => {
            return Ok(crate::jobs::install(
                index,
                native(frame, FD_DUP2, [a, b, 0, 0]),
            ));
        }
        Some(92) => fcntl(frame),
        Some(95) => {
            return Ok(crate::jobs::install(
                index,
                native(frame, FD_SYNC, [a, 0, 0, 0]),
            ));
        }
        Some(116) => {
            if b != 0 {
                return Err(45);
            }
            if a == 0 {
                return Ok(crate::jobs::install(index, core::future::ready(Ok(0))));
            }
            let seconds = crate::security::unix_time().map_err(errno)?;
            let mut time = [0; 16];
            time[..8].copy_from_slice(&seconds.to_le_bytes());
            unsafe {
                PROCESSES[current()].space.write(a, &time).map_err(errno)?;
            }
            Ok(0)
        }
        Some(197) => {
            if a != 0 || d != 0x1002 || frame.r8 as u32 != u32::MAX || frame.r9 != 0 {
                return Err(45);
            }
            if c & !7 != 0 {
                return Err(22);
            }
            if c & (VM_WRITE | VM_EXEC) == VM_WRITE | VM_EXEC {
                return Err(13);
            }
            if c & VM_READ == 0 {
                return Err(45);
            }
            let pages = page_length(b)? / PAGE_SIZE as u64;
            return Ok(crate::jobs::install(index, async move {
                native(frame, VM_RESERVE, [pages, c, 0, 0])
                    .await
                    .map_err(|error| if matches!(error, 14 | 69) { 12 } else { error })
            }));
        }
        Some(199) => {
            if c > 2 {
                return Err(22);
            }
            return Ok(crate::jobs::install(index, async move {
                native(frame, FD_SEEK, [a, b, c, 0]).await.map_err(|error| {
                    if error == 14 {
                        29
                    } else {
                        error
                    }
                })
            }));
        }
        Some(201) => {
            if b > i64::MAX as u64 {
                return Err(22);
            }
            return Ok(crate::jobs::install(
                index,
                native(frame, FD_TRUNCATE, [a, b, 0, 0]),
            ));
        }
        Some(220) => return Ok(crate::jobs::install(index, getattrlist(frame))),
        Some(338 | 340) => return Ok(crate::jobs::install(index, stat(frame, true))),
        Some(339) => return Ok(crate::jobs::install(index, stat(frame, false))),
        Some(500) => {
            if b > 256 {
                return Err(5);
            }
            if b != 0 {
                return Ok(crate::jobs::install(index, async move {
                    native(frame, RANDOM_BYTES, [a, b, 0, 0]).await?;
                    Ok(0)
                }));
            }
            Ok(0)
        }
        _ => {
            log!("darwin: unsupported syscall {:#x}\n", frame.rax);
            Err(78)
        }
    };
    crate::jobs::install(index, core::future::ready(result));
    Ok(())
}

async fn access(frame: Frame) -> DarwinResult {
    if frame.rsi & !7 != 0 {
        return Err(22);
    }
    let len = path_length(frame.rdi)?;
    let mut buffer = [0; MAX_PATH];
    let (path, _lease) = read_path(frame.rdi, len, &mut buffer)
        .await
        .map_err(errno)?;
    let stat = fs::stat(path).await.map_err(errno)?;
    if frame.rsi != 0 {
        crate::access::check(&stat, frame.rsi).map_err(errno)?;
    }
    Ok(0)
}
