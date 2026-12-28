//! Original core/holder IPC surface over genuine Minik local streams.
use super::native::{Fd, call};
use super::reactor::{self, Reactor};
use minik_abi as abi;
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

pub type AsyncRead = reactor::AsyncIo;
pub struct AsyncWrite(reactor::AsyncIo);

impl tokio::io::AsyncWrite for AsyncWrite {
    fn poll_write(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        bytes: &[u8],
    ) -> std::task::Poll<io::Result<usize>> {
        tokio::io::AsyncWrite::poll_write(std::pin::Pin::new(&mut self.get_mut().0), cx, bytes)
    }
    fn poll_flush(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<io::Result<()>> {
        tokio::io::AsyncWrite::poll_flush(std::pin::Pin::new(&mut self.get_mut().0), cx)
    }
    fn poll_shutdown(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<io::Result<()>> {
        tokio::io::AsyncWrite::poll_shutdown(std::pin::Pin::new(&mut self.get_mut().0), cx)
    }
}

impl Drop for AsyncWrite {
    fn drop(&mut self) {
        if let Err(error) = self.0.shutdown_write() {
            eprintln!("Minik owned writer shutdown failed: {error}");
        }
    }
}

struct Timeouts {
    read: AtomicU64,
    write: AtomicU64,
}

pub struct Stream {
    fd: Arc<Fd>,
    timeouts: Arc<Timeouts>,
}

fn path_text(path: &Path) -> io::Result<&str> {
    path.to_str()
        .filter(|text| {
            !text.is_empty() && text.len() <= abi::MAX_PATH && !text.as_bytes().contains(&0)
        })
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid native Minik endpoint name",
            )
        })
}

impl Stream {
    fn own(fd: Fd) -> io::Result<Self> {
        super::native::check_local_peer(fd.0)?;
        call(abi::FD_FLAGS, fd.0, abi::FD_NONBLOCK, 1)?;
        Ok(Self {
            fd: Arc::new(fd),
            timeouts: Arc::new(Timeouts {
                read: AtomicU64::new(u64::MAX),
                write: AtomicU64::new(u64::MAX),
            }),
        })
    }

    pub fn pair() -> io::Result<(Self, Self)> {
        let mut pair = [0u64; 2];
        call(abi::LOCAL_PAIR, pair.as_mut_ptr() as u64, 0, 0)?;
        let (a, b) = (Fd(pair[0]), Fd(pair[1]));
        Ok((Self::own(a)?, Self::own(b)?))
    }

    pub fn try_clone(&self) -> io::Result<Self> {
        Ok(Self {
            fd: self.fd.clone(),
            timeouts: self.timeouts.clone(),
        })
    }

    pub fn shutdown(&self, how: std::net::Shutdown) -> io::Result<()> {
        let how = match how {
            std::net::Shutdown::Read => abi::SHUTDOWN_READ,
            std::net::Shutdown::Write => abi::SHUTDOWN_WRITE,
            std::net::Shutdown::Both => abi::SHUTDOWN_BOTH,
        };
        call(abi::LOCAL_SHUTDOWN, self.fd.0, how, 0).map(|_| ())
    }

    fn set_timeout(target: &AtomicU64, timeout: Option<Duration>) -> io::Result<()> {
        let value = match timeout {
            None => u64::MAX,
            Some(duration) if duration.is_zero() => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "zero Minik stream timeout",
                ));
            }
            Some(duration) => {
                let millis = duration.as_nanos().div_ceil(1_000_000);
                u64::try_from(millis)
                    .ok()
                    .filter(|n| *n != u64::MAX)
                    .ok_or_else(|| {
                        io::Error::new(
                            io::ErrorKind::InvalidInput,
                            "Minik stream timeout too large",
                        )
                    })?
            }
        };
        target.store(value, Ordering::Relaxed);
        Ok(())
    }

    pub fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        Self::set_timeout(&self.timeouts.read, timeout)
    }

    pub fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        Self::set_timeout(&self.timeouts.write, timeout)
    }

    pub fn supports_half_close(&self) -> bool {
        true
    }

    fn ready(&self, events: u64) -> io::Result<()> {
        let mut poll = abi::PollFd {
            fd: self.fd.0 as i64,
            events,
            revents: 0,
        };
        let timeout = if events == abi::POLL_READ {
            &self.timeouts.read
        } else {
            &self.timeouts.write
        };
        let count = call(
            abi::FD_POLL,
            (&raw mut poll) as u64,
            1,
            timeout.load(Ordering::Relaxed),
        )?;
        if poll.revents & abi::POLL_INVALID != 0 {
            return Err(io::Error::from_raw_os_error(abi::BAD_FD as i32));
        }
        if count == 0 {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Minik stream timeout",
            ));
        }
        Ok(())
    }
}

impl Read for &Stream {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        if bytes.is_empty() {
            return Ok(0);
        }
        loop {
            self.ready(abi::POLL_READ)?;
            match call(
                abi::FD_READ,
                self.fd.0,
                bytes.as_mut_ptr() as u64,
                bytes.len() as u64,
            ) {
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => continue,
                Ok(n) if n > bytes.len() => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "Minik read count",
                    ));
                }
                result => return result,
            }
        }
    }
}

impl Read for Stream {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        (&*self).read(bytes)
    }
}

impl Write for &Stream {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.is_empty() {
            return Ok(0);
        }
        loop {
            self.ready(abi::POLL_WRITE)?;
            match call(
                abi::FD_WRITE,
                self.fd.0,
                bytes.as_ptr() as u64,
                bytes.len() as u64,
            ) {
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => continue,
                Ok(n) if n > bytes.len() => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "Minik write count",
                    ));
                }
                result => return result,
            }
        }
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
        (&*self).flush()
    }
}

pub struct Listener {
    fd: Fd,
    _marker: super::endpoint::Marker,
}

impl Listener {
    pub fn incoming(&self) -> impl Iterator<Item = io::Result<Stream>> + '_ {
        std::iter::from_fn(move || {
            Some(call(abi::LOCAL_ACCEPT, self.fd.0, 0, 0).and_then(|fd| Stream::own(Fd(fd as u64))))
        })
    }
}

pub fn listen(path: &Path) -> io::Result<Listener> {
    let text = path_text(path)?;
    let marker = super::endpoint::Marker::reserve(path)?;
    let fd = Fd(call(
        abi::LOCAL_LISTEN,
        text.as_ptr() as u64,
        text.len() as u64,
        4,
    )? as u64);
    Ok(Listener { fd, _marker: marker.publish()? })
}

pub fn connect(path: &Path) -> io::Result<Stream> {
    let text = path_text(path)?;
    Stream::own(Fd(call(
        abi::LOCAL_CONNECT,
        text.as_ptr() as u64,
        text.len() as u64,
        0,
    )? as u64))
}

pub fn remove_endpoint(path: &Path) {
    if let Err(error) = super::endpoint::remove(path) {
        eprintln!("Minik endpoint marker cleanup refused: {}: {error}", path.display());
    }
}

pub struct BoundListener {
    reactor: Arc<Reactor>,
    listener: reactor::AsyncListener,
    _marker: super::endpoint::Marker,
}

pub struct AsyncListener(BoundListener);

impl AsyncListener {
    pub fn bind(path: &Path) -> io::Result<BoundListener> {
        let text = path_text(path)?;
        let marker = super::endpoint::Marker::reserve(path)?;
        let reactor = Arc::new(Reactor::new()?);
        let listener = reactor.bind(text)?;
        Ok(BoundListener { reactor, listener, _marker: marker.publish()? })
    }

    pub fn serve(bound: BoundListener) -> io::Result<Self> {
        Ok(Self(bound))
    }

    pub async fn accept(&mut self) -> io::Result<(AsyncRead, AsyncWrite)> {
        let io = self.0.listener.accept(&self.0.reactor).await?;
        io.check_local_peer()?;
        Ok((io.clone(), AsyncWrite(io)))
    }
}

pub async fn reply_closed(read: &AsyncRead) {
    loop {
        match read.peer_read_closed() {
            Ok(true) => return,
            Ok(false) => {}
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => {
                eprintln!("Minik reply-close probe failed: {e}");
                return;
            }
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}
