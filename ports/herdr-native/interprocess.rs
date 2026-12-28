//! Synchronous interprocess platform backend over genuine Minik local streams.
use super::{
    endpoint::Marker,
    native::{Fd, call},
};
use crate::{
    TryClone,
    error::ReuniteError,
    local_socket::{
        ConnectOptions, ListenerNonblockingMode, ListenerOptions, Name, NameInner, traits,
    },
};
use minik_abi as abi;
use std::{
    io::{self, Read, Write},
    iter::FusedIterator,
    path::{Component, Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

fn name_path(name: &Name<'_>) -> io::Result<PathBuf> {
    let NameInner::MinikPath(text) = &name.0;
    let text = text
        .to_str()
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    if text.is_empty() || text.as_bytes().contains(&0) {
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    }
    let input = Path::new(text);
    let absolute = if input.is_absolute() {
        input.to_owned()
    } else {
        std::env::current_dir()?.join(input)
    };
    let mut normalized = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::ParentDir => {
                normalized.pop();
            }
            Component::CurDir => {}
            other => normalized.push(other.as_os_str()),
        }
    }
    if normalized.as_os_str().len() > abi::MAX_PATH {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Minik local name exceeds 128 bytes",
        ));
    }
    Ok(normalized)
}

fn path_call(number: u64, path: &Path, extra: u64) -> io::Result<usize> {
    let text = path
        .to_str()
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    call(number, text.as_ptr() as u64, text.len() as u64, extra)
}

struct Inner {
    fd: Fd,
    nonblocking: AtomicBool,
    recv_timeout: AtomicU64,
    send_timeout: AtomicU64,
}

pub struct Stream(Arc<Inner>);
impl std::fmt::Debug for Stream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("MinikLocalStream")
            .field(&self.0.fd.0)
            .finish()
    }
}
impl crate::Sealed for Stream {}
impl Stream {
    pub fn native_send_timeout(&self) -> Option<Duration> {
        let timeout = self.0.send_timeout.load(Ordering::Relaxed);
        (timeout != u64::MAX).then(|| Duration::from_millis(timeout))
    }
    pub fn native_descriptor(&self) -> u64 {
        self.0.fd.0
    }
    fn own(fd: Fd, nonblocking: bool) -> io::Result<Self> {
        // Credentials come from the kernel, not the filesystem marker or a handshake.
        super::native::check_local_peer(fd.0)?;
        call(abi::FD_FLAGS, fd.0, abi::FD_NONBLOCK, 1)?;
        Ok(Self(Arc::new(Inner {
            fd,
            nonblocking: AtomicBool::new(nonblocking),
            recv_timeout: AtomicU64::new(u64::MAX),
            send_timeout: AtomicU64::new(u64::MAX),
        })))
    }
    fn timeout(target: &AtomicU64, value: Option<Duration>) -> io::Result<()> {
        let milliseconds = match value {
            None => u64::MAX,
            Some(value) if value.is_zero() => {
                return Err(io::Error::from(io::ErrorKind::InvalidInput));
            }
            Some(value) => u64::try_from(value.as_nanos().div_ceil(1_000_000))
                .ok()
                .filter(|value| *value < u64::MAX)
                .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?,
        };
        target.store(milliseconds, Ordering::Relaxed);
        Ok(())
    }
    fn transfer(&self, number: u64, address: u64, length: usize, events: u64) -> io::Result<usize> {
        if length == 0 {
            return Ok(0);
        }
        let start = Instant::now();
        let timeout = if events == abi::POLL_READ {
            &self.0.recv_timeout
        } else {
            &self.0.send_timeout
        };
        let timeout = timeout.load(Ordering::Relaxed);
        loop {
            match call(number, self.0.fd.0, address, length as u64) {
                Err(error)
                    if error.kind() == io::ErrorKind::WouldBlock
                        && !self.0.nonblocking.load(Ordering::Relaxed) => {}
                Ok(count) if count > length => {
                    return Err(io::Error::from(io::ErrorKind::InvalidData));
                }
                result => return result,
            }
            let remaining = if timeout == u64::MAX {
                u64::MAX
            } else {
                let remaining = Duration::from_millis(timeout)
                    .checked_sub(start.elapsed())
                    .filter(|value| !value.is_zero())
                    .ok_or_else(|| io::Error::from(io::ErrorKind::TimedOut))?;
                remaining.as_nanos().div_ceil(1_000_000) as u64
            };
            let mut poll = abi::PollFd {
                fd: self.0.fd.0 as i64,
                events,
                revents: 0,
            };
            if call(abi::FD_POLL, (&raw mut poll) as u64, 1, remaining)? == 0 {
                return Err(io::Error::from(io::ErrorKind::TimedOut));
            }
            if poll.revents & abi::POLL_INVALID != 0 {
                return Err(io::Error::from_raw_os_error(abi::BAD_FD as i32));
            }
        }
    }
}
impl Read for &Stream {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        self.transfer(
            abi::FD_READ,
            bytes.as_mut_ptr() as u64,
            bytes.len(),
            abi::POLL_READ,
        )
    }
}
impl Read for Stream {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        (&*self).read(bytes)
    }
}
impl Write for &Stream {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.transfer(
            abi::FD_WRITE,
            bytes.as_ptr() as u64,
            bytes.len(),
            abi::POLL_WRITE,
        )
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
impl Write for Stream {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        (&*self).write(bytes)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
impl TryClone for Stream {
    fn try_clone(&self) -> io::Result<Self> {
        Ok(Self(self.0.clone()))
    }
}
impl traits::StreamCommon for Stream {
    // Native connect is synchronous and transfer errors are returned by the operation.
    fn take_error(&self) -> io::Result<Option<io::Error>> {
        Ok(None)
    }
    fn peer_creds(&self) -> io::Result<crate::local_socket::PeerCreds> {
        let mut peer = abi::LocalPeer::default();
        call(abi::LOCAL_PEER, self.0.fd.0, (&raw mut peer) as u64, 0)?;
        Ok(PeerCreds {
            pid: u32::try_from(peer.pid)
                .map_err(|_| io::Error::from(io::ErrorKind::InvalidData))?,
            uid: peer.uid,
            gid: peer.gid,
        }
        .into())
    }
}
#[derive(Debug)]
pub struct RecvHalf {
    stream: Stream,
    pair: Arc<()>,
}
#[derive(Debug)]
pub struct SendHalf {
    stream: Stream,
    pair: Arc<()>,
}
impl crate::Sealed for RecvHalf {}
impl crate::Sealed for SendHalf {}
impl traits::Stream for Stream {
    type RecvHalf = RecvHalf;
    type SendHalf = SendHalf;
    fn from_options(options: &ConnectOptions<'_>) -> io::Result<Self> {
        let timeout = options
            .get_wait_mode()
            .timeout_or_unsupported("Minik cannot defer local connect")?;
        let path = name_path(&options.name)?;
        let start = Instant::now();
        loop {
            match path_call(abi::LOCAL_CONNECT, &path, 0) {
                Ok(fd) => return Self::own(Fd(fd as u64), options.get_nonblocking_stream()),
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    if timeout.is_some_and(|timeout| start.elapsed() >= timeout) {
                        return Err(io::Error::from(io::ErrorKind::TimedOut));
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
                Err(error) => return Err(error),
            }
        }
    }
    fn set_nonblocking(&self, value: bool) -> io::Result<()> {
        self.0.nonblocking.store(value, Ordering::Relaxed);
        Ok(())
    }
    fn set_recv_timeout(&self, value: Option<Duration>) -> io::Result<()> {
        Self::timeout(&self.0.recv_timeout, value)
    }
    fn set_send_timeout(&self, value: Option<Duration>) -> io::Result<()> {
        Self::timeout(&self.0.send_timeout, value)
    }
    fn split(self) -> (RecvHalf, SendHalf) {
        let pair = Arc::new(());
        (
            RecvHalf {
                stream: Self(self.0.clone()),
                pair: pair.clone(),
            },
            SendHalf { stream: self, pair },
        )
    }
    fn reunite(rh: RecvHalf, sh: SendHalf) -> traits::ReuniteResult<Self> {
        if !Arc::ptr_eq(&rh.pair, &sh.pair) {
            return Err(ReuniteError { rh, sh });
        }
        Ok(rh.stream)
    }
}
impl Read for &RecvHalf {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        (&self.stream).read(bytes)
    }
}
impl Read for RecvHalf {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        (&*self).read(bytes)
    }
}
impl Write for &SendHalf {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        (&self.stream).write(bytes)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
impl Write for SendHalf {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        (&*self).write(bytes)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
impl traits::RecvHalf for RecvHalf {
    type Stream = Stream;
    fn set_timeout(&self, value: Option<Duration>) -> io::Result<()> {
        Stream::timeout(&self.stream.0.recv_timeout, value)
    }
}
impl traits::SendHalf for SendHalf {
    type Stream = Stream;
    fn set_timeout(&self, value: Option<Duration>) -> io::Result<()> {
        Stream::timeout(&self.stream.0.send_timeout, value)
    }
}

pub struct Listener {
    fd: Fd,
    marker: Marker,
    mode: AtomicU8,
}
impl crate::Sealed for Listener {}
impl std::fmt::Debug for Listener {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("MinikLocalListener")
            .field(&self.fd.0)
            .finish()
    }
}
impl traits::Listener for Listener {
    type Stream = Stream;
    fn from_options(options: ListenerOptions<'_>) -> io::Result<Self> {
        if options.get_try_overwrite() {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "Minik requires explicit stale endpoint removal",
            ));
        }
        let path = name_path(&options.name)?;
        let marker = Marker::reserve(&path)?;
        let fd = Fd(path_call(abi::LOCAL_LISTEN, &path, 4)? as u64);
        call(abi::FD_FLAGS, fd.0, abi::FD_NONBLOCK, 1)?;
        let mut marker = marker.publish()?;
        marker.set_reclaim(options.get_reclaim_name());
        Ok(Self {
            fd,
            marker,
            mode: AtomicU8::new(ListenerNonblockingMode::from_bool(
                options.get_nonblocking_accept(),
                options.get_nonblocking_stream(),
            ) as u8),
        })
    }
    fn accept(&self) -> io::Result<Stream> {
        loop {
            let mode = self.mode.load(Ordering::Relaxed);
            match call(abi::LOCAL_ACCEPT, self.fd.0, 0, 0) {
                Ok(fd) => return Stream::own(Fd(fd as u64), mode & 2 != 0),
                Err(error) if error.kind() == io::ErrorKind::WouldBlock && mode & 1 == 0 => {
                    let mut poll = abi::PollFd {
                        fd: self.fd.0 as i64,
                        events: abi::POLL_READ,
                        revents: 0,
                    };
                    call(abi::FD_POLL, (&raw mut poll) as u64, 1, u64::MAX)?;
                    if poll.revents & abi::POLL_INVALID != 0 {
                        return Err(io::Error::from_raw_os_error(abi::BAD_FD as i32));
                    }
                }
                Err(error) => return Err(error),
            }
        }
    }
    fn set_nonblocking(&self, value: ListenerNonblockingMode) -> io::Result<()> {
        self.mode.store(value as u8, Ordering::Relaxed);
        Ok(())
    }
    fn do_not_reclaim_name_on_drop(&mut self) {
        self.marker.set_reclaim(false);
    }
}
impl Iterator for Listener {
    type Item = io::Result<Stream>;
    fn next(&mut self) -> Option<Self::Item> {
        Some(traits::Listener::accept(self))
    }
}
impl FusedIterator for Listener {}

pub type Pid = u32;
#[derive(Clone, Copy, Debug)]
pub struct PeerCreds {
    pid: Pid,
    uid: u32,
    gid: u32,
}
impl PeerCreds {
    pub fn pid(&self) -> Option<Pid> {
        Some(self.pid)
    }
    pub fn euid(&self) -> Option<u32> {
        Some(self.uid)
    }
    pub fn egid(&self) -> Option<u32> {
        Some(self.gid)
    }
    pub fn groups(&self) -> Option<&[u32]> {
        None
    }
}
pub mod peer_creds {
    pub use super::{PeerCreds, Pid};
}
pub mod dispatch_sync {
    use crate::local_socket::{ConnectOptions, Listener, ListenerOptions, Stream, traits};
    use std::io;
    pub fn listen(options: ListenerOptions<'_>) -> io::Result<Listener> {
        options
            .create_sync_as::<super::Listener>()
            .map(Listener::from)
    }
    pub fn connect(options: &ConnectOptions<'_>) -> io::Result<Stream> {
        traits::Stream::from_options(options).map(|stream: super::Stream| Stream::from(stream))
    }
}
pub mod name_type {
    use crate::local_socket::{Name, NameInner};
    use std::{
        borrow::Cow,
        ffi::{CStr, OsStr, OsString},
        io,
    };
    pub fn map_generic_path_osstr(path: Cow<'_, OsStr>) -> io::Result<Name<'_>> {
        let value = path
            .to_str()
            .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        if value.is_empty() || value.as_bytes().contains(&0) {
            return Err(io::Error::from(io::ErrorKind::InvalidInput));
        }
        Ok(Name(NameInner::MinikPath(path)))
    }
    pub fn map_generic_path_cstr(path: Cow<'_, CStr>) -> io::Result<Name<'_>> {
        let value = std::str::from_utf8(path.to_bytes())
            .map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
        map_generic_path_osstr(Cow::Owned(OsString::from(value)))
    }
    pub fn map_generic_namespaced_osstr(name: Cow<'_, OsStr>) -> io::Result<Name<'_>> {
        let value = name
            .to_str()
            .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        if value.is_empty() || value.contains('/') || value.as_bytes().contains(&0) {
            return Err(io::Error::from(io::ErrorKind::InvalidInput));
        }
        map_generic_path_osstr(Cow::Owned(
            std::env::temp_dir().join(value).into_os_string(),
        ))
    }
    pub fn map_generic_namespaced_cstr(name: Cow<'_, CStr>) -> io::Result<Name<'_>> {
        let value = std::str::from_utf8(name.to_bytes())
            .map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
        map_generic_namespaced_osstr(Cow::Owned(OsString::from(value)))
    }
}
