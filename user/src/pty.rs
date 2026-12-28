//! Bounded descriptors, local rights transfer and physical Console modes.
//! There is no PTY endpoint or graphical-terminal spawn API.
use crate::*;

fn call(number: u64, a: u64, b: u64, c: u64) -> Result<usize> {
    result(unsafe { raw_syscall(number, a, b, c, 0) })
}

pub fn flags(fd: u64, value: Option<u64>) -> Result<u64> {
    call(FD_FLAGS, fd, value.unwrap_or(0), u64::from(value.is_some())).map(|n| n as u64)
}

pub fn count() -> Result<usize> {
    call(FD_COUNT, 0, 0, 0)
}

pub fn poll(fds: &mut [PollFd], timeout_ms: i64) -> Result<usize> {
    call(FD_POLL, fds.as_mut_ptr() as u64, fds.len() as u64, timeout_ms as u64)
}

pub fn get(fd: u64) -> Result<Termios> {
    let mut value = Termios::default();
    call(TTY_GET, fd, &mut value as *mut _ as u64, 0)?;
    Ok(value)
}

pub fn set(fd: u64, value: Termios) -> Result<()> {
    call(TTY_SET, fd, &value as *const _ as u64, 0).map(|_| ())
}

pub fn dup(fd: u64) -> Result<u64> {
    call(FD_DUP, fd, 0, 0).map(|n| n as u64)
}

pub fn session(pid: u64) -> Result<SessionInfo> {
    let mut info = SessionInfo::default();
    call(PROCESS_SESSION, 1, pid, &mut info as *mut _ as u64)?;
    Ok(info)
}

pub fn setsid() -> Result<u64> {
    call(PROCESS_SESSION, 0, 0, 0).map(|n| n as u64)
}

pub fn set_group(pid: u64, group: u64) -> Result<()> {
    call(PROCESS_SESSION, 2, pid, group).map(|_| ())
}

pub fn local_pair() -> Result<[u64; 2]> {
    let mut pair = [0; 2];
    call(LOCAL_PAIR, pair.as_mut_ptr() as u64, 0, 0)?;
    Ok(pair)
}

pub fn listen(path: &str, backlog: u64) -> Result<u64> {
    call(LOCAL_LISTEN, path.as_ptr() as u64, path.len() as u64, backlog).map(|n| n as u64)
}

pub fn connect(path: &str) -> Result<u64> {
    call(LOCAL_CONNECT, path.as_ptr() as u64, path.len() as u64, 0).map(|n| n as u64)
}

pub fn accept(fd: u64) -> Result<u64> {
    call(LOCAL_ACCEPT, fd, 0, 0).map(|n| n as u64)
}

pub fn peer(fd: u64) -> Result<LocalPeer> {
    let mut peer = LocalPeer::default();
    call(LOCAL_PEER, fd, &mut peer as *mut _ as u64, 0)?;
    Ok(peer)
}

pub fn send(fd: u64, bytes: &[u8], rights: &[u64]) -> Result<usize> {
    if rights.len() > LOCAL_RIGHTS {
        return Err(TOO_LARGE);
    }
    let mut request = LocalMessage {
        buffer: bytes.as_ptr() as u64,
        length: bytes.len() as u64,
        count: rights.len() as u64,
        ..LocalMessage::default()
    };
    request.rights[..rights.len()].copy_from_slice(rights);
    call(LOCAL_SEND, fd, &request as *const _ as u64, 0)
}

pub fn recv(fd: u64, bytes: &mut [u8], rights: &mut [u64]) -> Result<(usize, usize)> {
    if rights.len() > LOCAL_RIGHTS {
        return Err(TOO_LARGE);
    }
    let mut request = LocalMessage {
        buffer: bytes.as_mut_ptr() as u64,
        length: bytes.len() as u64,
        count: rights.len() as u64,
        ..LocalMessage::default()
    };
    let len = call(LOCAL_RECV, fd, &mut request as *mut _ as u64, 0)?;
    rights[..request.count as usize].copy_from_slice(&request.rights[..request.count as usize]);
    Ok((len, request.count as usize))
}
