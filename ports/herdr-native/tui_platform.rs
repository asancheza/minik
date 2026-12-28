//! Native descriptor and signal bridges for the original TUI.
use crate::minik::{
    files,
    native::{call, Fd},
};
use minik_abi as abi;
use std::{
    io::{self, Read, Write},
    os::fd::{AsRawFd, OwnedFd},
    path::Path,
    time::Duration,
};

pub(crate) fn initialize_terminal() -> io::Result<()> {
    use std::io::IsTerminal;
    if !std::io::stdin().is_terminal() {
        return Ok(());
    }
    match call(abi::TTY_CONTROL, 0, 1, 0) {
        Ok(_) => {}
        Err(error) if error.raw_os_error() == Some(abi::UNAVAILABLE as i32) => {
            // Native Console has termios/geometry but is not an attachable PTY slave.
            return Ok(());
        }
        Err(error) => return Err(error),
    }
    let pid = u64::from(std::process::id());
    let mut session = abi::SessionInfo::default();
    call(abi::PROCESS_SESSION, 1, pid, (&raw mut session) as u64)?;
    if session.tty == 0 {
        if session.session != pid {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "native terminal attachment requires an explicitly created session",
            ));
        }
        call(abi::TTY_CONTROL, 0, 0, 0)?;
    }
    Ok(())
}

fn stream_fd(stream: &crate::ipc::LocalStream) -> u64 {
    let crate::ipc::LocalStream::Native(stream) = stream;
    stream.native_descriptor()
}
fn poll(fd: u64, events: u64, timeout: u64) -> io::Result<bool> {
    let mut poll = abi::PollFd {
        fd: fd as i64,
        events,
        revents: 0,
    };
    let result = call(abi::FD_POLL, (&raw mut poll) as u64, 1, timeout)?;
    if poll.revents & abi::POLL_INVALID != 0 {
        return Err(io::Error::from_raw_os_error(abi::BAD_FD as i32));
    }
    Ok(result > 0)
}
pub(crate) fn poll_fd_readable(fd: i32, timeout_ms: i32) -> io::Result<bool> {
    if fd < 0 || timeout_ms < -1 {
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    }
    poll(
        fd as u64,
        abi::POLL_READ,
        if timeout_ms == -1 {
            u64::MAX
        } else {
            timeout_ms as u64
        },
    )
}
pub(crate) fn read_fd(fd: i32, bytes: &mut [u8]) -> io::Result<usize> {
    if fd < 0 {
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    }
    let count = call(
        abi::FD_READ,
        fd as u64,
        bytes.as_mut_ptr() as u64,
        bytes.len() as u64,
    )?;
    if count > bytes.len() {
        return Err(io::Error::from(io::ErrorKind::InvalidData));
    }
    Ok(count)
}
pub(crate) fn wait_client_stream_readable(
    stream: &crate::ipc::LocalStream,
    timeout: Duration,
) -> io::Result<()> {
    poll(
        stream_fd(stream),
        abi::POLL_READ,
        timeout.as_millis().clamp(1, 100) as u64,
    )
    .map(|_| ())
}
pub(crate) fn shutdown_client_stream(stream: &crate::ipc::LocalStream) -> io::Result<()> {
    call(
        abi::LOCAL_SHUTDOWN,
        stream_fd(stream),
        abi::SHUTDOWN_BOTH,
        0,
    )
    .map(|_| ())
}
pub(crate) fn local_stream_peer_description(stream: &crate::ipc::LocalStream) -> Option<String> {
    use interprocess::local_socket::traits::StreamCommon;
    match stream.peer_creds() {
        Ok(peer) => Some(format!(
            "pid {:?}, uid {:?}, gid {:?}",
            peer.pid(),
            peer.euid(),
            peer.egid()
        )),
        Err(error) => {
            tracing::warn!(%error, "native peer identity unavailable");
            None
        }
    }
}

pub(crate) struct ChildPipe(std::fs::File);
impl ChildPipe {
    pub(crate) fn new_reader(pipe: impl Into<OwnedFd>) -> io::Result<Self> {
        let file = std::fs::File::from(pipe.into());
        call(abi::FD_FLAGS, file.as_raw_fd() as u64, abi::FD_NONBLOCK, 1)?;
        Ok(Self(file))
    }
    pub(crate) fn new_writer(pipe: impl Into<OwnedFd>) -> io::Result<Self> {
        Self::new_reader(pipe)
    }
    pub(crate) fn wait(&self, writing: bool) -> io::Result<()> {
        poll(
            self.0.as_raw_fd() as u64,
            if writing {
                abi::POLL_WRITE
            } else {
                abi::POLL_READ
            },
            50,
        )
        .map(|_| ())
    }
}
impl Read for ChildPipe {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        self.0.read(bytes)
    }
}
impl Write for ChildPipe {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.write(bytes)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}
pub(crate) struct RemoteBridgeWake {
    reader: Fd,
    writer: Fd,
}
impl RemoteBridgeWake {
    pub(crate) fn new() -> io::Result<Self> {
        let mut pair = [0u64; 2];
        call(abi::LOCAL_PAIR, pair.as_mut_ptr() as u64, 0, 0)?;
        Ok(Self {
            reader: Fd(pair[0]),
            writer: Fd(pair[1]),
        })
    }
    pub(crate) fn cancel(&self) -> io::Result<()> {
        call(abi::LOCAL_SHUTDOWN, self.writer.0, abi::SHUTDOWN_WRITE, 0).map(|_| ())
    }
    pub(crate) fn wait(&self, stream: &crate::ipc::LocalStream) -> io::Result<()> {
        let mut fds = [
            abi::PollFd {
                fd: stream_fd(stream) as i64,
                events: abi::POLL_READ,
                revents: 0,
            },
            abi::PollFd {
                fd: self.reader.0 as i64,
                events: abi::POLL_READ,
                revents: 0,
            },
        ];
        call(abi::FD_POLL, fds.as_mut_ptr() as u64, 2, u64::MAX)?;
        if fds.iter().any(|fd| fd.revents & abi::POLL_INVALID != 0) {
            return Err(io::Error::from_raw_os_error(abi::BAD_FD as i32));
        }
        Ok(())
    }
}
pub(crate) fn ignore_server_hangup() {
    ctrlc::minik_prepare_signals().expect("native server signal installation failed");
}
static LAST_HANGUP: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
pub(crate) fn recent_server_hangup() -> bool {
    LAST_HANGUP
        .lock()
        .expect("native hangup timestamp poisoned")
        .is_some_and(|time| time.elapsed() <= Duration::from_secs(5))
}
pub(crate) fn spawn_server_signal_monitor(
    on_quit: impl Fn(super::ServerQuitSignal) + Send + Sync + 'static,
) {
    ctrlc::set_handler(move || {
        let signals = ctrlc::minik_delivered_signals();
        if signals & (1 << abi::SIGNAL_HUP) != 0 {
            *LAST_HANGUP
                .lock()
                .expect("native hangup timestamp poisoned") = Some(std::time::Instant::now());
            tracing::info!("ignoring native SIGHUP; server keeps running");
        }
        if signals & (1 << abi::SIGNAL_INT) != 0 {
            on_quit(super::ServerQuitSignal::Interrupt);
        }
        if signals & (1 << abi::SIGNAL_TERM) != 0 {
            on_quit(super::ServerQuitSignal::Terminate);
        }
    })
    .expect("native server signal monitor installation failed");
}
pub(crate) fn restrict_socket_permissions(path: &Path, mode: u32) -> io::Result<()> {
    let file = std::fs::File::open(path)?;
    call(abi::FD_CHMOD, file.as_raw_fd() as u64, u64::from(mode), 0).map(|_| ())
}
pub(crate) fn socket_identity(path: &Path) -> io::Result<(std::sync::Arc<std::fs::File>, u64)> {
    let file = std::fs::File::open(path)?;
    if !files::private_launch_file(&file, path)? {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "unsafe native socket marker",
        ));
    }
    let mut stat = abi::FileStat::default();
    call(
        abi::FSTAT,
        file.as_raw_fd() as u64,
        (&raw mut stat) as u64,
        0,
    )?;
    Ok((std::sync::Arc::new(file), stat.node))
}
pub(crate) fn check_config_write_target(path: &Path) -> io::Result<()> {
    check_config_parent(path)?;
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    let mut stat = abi::FileStat::default();
    call(
        abi::FSTAT,
        file.as_raw_fd() as u64,
        (&raw mut stat) as u64,
        0,
    )?;
    if stat.kind != 0 || stat.uid != files::user_id()? || stat.mode & 0o022 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "unsafe native configuration owner/mode",
        ));
    }
    validate_named_file(path, &stat)
}
fn check_config_parent(path: &Path) -> io::Result<()> {
    let absolute = if path.is_absolute() {
        path.to_owned()
    } else {
        std::env::current_dir()?.join(path)
    };
    let uid = files::user_id()?;
    for parent in absolute.ancestors().skip(1) {
        let stat = match named_stat(parent) {
            Ok(stat) => stat,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        // Native directories have no POSIX sticky-bit exception.
        if stat.kind != 1 || stat.uid != uid || stat.mode & 0o022 != 0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "unsafe native configuration directory",
            ));
        }
    }
    Ok(())
}
fn named_stat(path: &Path) -> io::Result<abi::FileStat> {
    let path = path
        .to_str()
        .filter(|path| !path.as_bytes().contains(&0))
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    let mut named = abi::FileStat::default();
    crate::minik::native::call4(
        abi::STAT,
        path.as_ptr() as u64,
        path.len() as u64,
        (&raw mut named) as u64,
        0,
    )?;
    Ok(named)
}
fn validate_named_file(path: &Path, retained: &abi::FileStat) -> io::Result<()> {
    let named = named_stat(path)?;
    if named.node != retained.node
        || named.kind != retained.kind
        || named.uid != retained.uid
        || named.mode != retained.mode
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "native configuration node was replaced",
        ));
    }
    Ok(())
}
pub(crate) fn write_existing_config(_path: &Path, _contents: &[u8]) -> io::Result<bool> {
    // As on Unix, use the original atomic replacement path rather than in-place writes.
    Ok(false)
}
pub(crate) fn create_config_temporary(path: &Path, private: bool) -> io::Result<std::fs::File> {
    use std::os::fd::FromRawFd;
    check_config_parent(path)?;
    let path = path
        .to_str()
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    let fd = crate::minik::native::call4(
        abi::FD_OPEN,
        path.as_ptr() as u64,
        path.len() as u64,
        abi::OPEN_WRITE | abi::OPEN_CREATE | abi::OPEN_EXCLUSIVE | abi::OPEN_MODE,
        if private { 0o600 } else { 0o644 },
    )?;
    Ok(unsafe { std::fs::File::from_raw_fd(fd as i32) })
}
pub(crate) fn write_config_temporary(
    source: Option<&Path>,
    temporary: &Path,
    contents: &[u8],
) -> io::Result<()> {
    check_config_parent(temporary)?;
    let mut output = std::fs::OpenOptions::new().write(true).open(temporary)?;
    let mut target = abi::FileStat::default();
    call(
        abi::FSTAT,
        output.as_raw_fd() as u64,
        (&raw mut target) as u64,
        0,
    )?;
    if target.kind != 0 || target.uid != files::user_id()? || target.mode & 0o022 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "unsafe native configuration temporary",
        ));
    }
    validate_named_file(temporary, &target)?;
    output.set_len(0)?;
    if let Some(path) = source {
        check_config_write_target(path)?;
        let input = std::fs::File::open(path)?;
        let mut stat = abi::FileStat::default();
        call(
            abi::FSTAT,
            input.as_raw_fd() as u64,
            (&raw mut stat) as u64,
            0,
        )?;
        call(abi::FD_CHMOD, output.as_raw_fd() as u64, stat.mode, 0)?;
    }
    output.write_all(contents)?;
    output.sync_all()
}
pub(crate) struct ClientStreamReader<'a>(pub(crate) &'a mut crate::ipc::LocalStream);
impl Read for ClientStreamReader<'_> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        loop {
            match self.0.read(bytes) {
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    poll(stream_fd(self.0), abi::POLL_READ, u64::MAX)?;
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                result => return result,
            }
        }
    }
}
pub(crate) fn write_client_stream(
    stream: &crate::ipc::LocalStream,
    mut bytes: &[u8],
) -> io::Result<()> {
    let crate::ipc::LocalStream::Native(inner) = stream;
    let timeout = inner.native_send_timeout();
    let mut progress = std::time::Instant::now();
    let mut writer = stream;
    while !bytes.is_empty() {
        match writer.write(bytes) {
            Ok(0) => return Err(io::Error::from(io::ErrorKind::WriteZero)),
            Ok(count) => {
                bytes = &bytes[count..];
                progress = std::time::Instant::now();
                continue;
            }
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                ) => {}
            Err(error) => return Err(error),
        }
        let remaining = match timeout {
            None => u64::MAX,
            Some(timeout) => match timeout
                .checked_sub(progress.elapsed())
                .filter(|time| !time.is_zero())
            {
                Some(time) => time.as_nanos().div_ceil(1_000_000) as u64,
                None => {
                    shutdown_client_stream(stream)?;
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "terminal observer stopped receiving output",
                    ));
                }
            },
        };
        poll(stream_fd(stream), abi::POLL_WRITE, remaining)?;
    }
    Ok(())
}
