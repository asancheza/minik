//! Bounded native local-I/O readiness; not a Mio/epoll implementation.
use super::native::{Fd, call};
use minik_abi as abi;
use std::io;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::task::{Context, Poll, Waker};

const CAPACITY: usize = 8;

#[derive(Default)]
struct Waiters {
    read: Option<Waker>,
    write: Option<Waker>,
}

struct Entry {
    fd: Fd,
    interest: AtomicU64,
    closed: AtomicBool,
    waiters: Mutex<Waiters>,
}

struct Shared {
    read_wake: Fd,
    write_wake: Fd,
    entries: Mutex<Vec<Weak<Entry>>>,
    error: AtomicI32,
}

impl Shared {
    fn check(&self) -> io::Result<()> {
        let error = self.error.load(Ordering::Acquire);
        if error == 0 {
            Ok(())
        } else {
            Err(io::Error::from_raw_os_error(error))
        }
    }

    fn wake(&self) -> io::Result<()> {
        let byte = [1u8];
        match call(abi::FD_WRITE, self.write_wake.0, byte.as_ptr() as u64, 1) {
            Ok(_) => Ok(()),
            // A full wake pipe already guarantees the poller is runnable.
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(()),
            Err(error) => Err(error),
        }
    }

    fn entries(&self) -> Vec<Arc<Entry>> {
        let mut entries = self.entries.lock().unwrap();
        entries.retain(|entry| {
            entry
                .upgrade()
                .is_some_and(|entry| !entry.closed.load(Ordering::Acquire))
        });
        entries.iter().filter_map(Weak::upgrade).collect()
    }
}

pub struct Reactor {
    shared: Arc<Shared>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl Reactor {
    pub fn new() -> io::Result<Self> {
        let mut wake = [0u64; 2];
        call(abi::FD_PIPE, wake.as_mut_ptr() as u64, 0, 0)?;
        let shared = Arc::new(Shared {
            read_wake: Fd(wake[0]),
            write_wake: Fd(wake[1]),
            entries: Mutex::new(Vec::new()),
            error: AtomicI32::new(0),
        });
        for fd in [shared.read_wake.0, shared.write_wake.0] {
            call(abi::FD_FLAGS, fd, abi::FD_NONBLOCK, 1)?;
        }
        let state = shared.clone();
        let worker = std::thread::Builder::new()
            .stack_size(64 * 1024)
            .spawn(move || run(state))?;
        Ok(Self {
            shared,
            worker: Some(worker),
        })
    }

    fn register(&self, fd: Fd) -> io::Result<Arc<Registration>> {
        self.shared.check()?;
        call(abi::FD_FLAGS, fd.0, abi::FD_NONBLOCK, 1)?;
        let mut entries = self.shared.entries.lock().unwrap();
        entries.retain(|entry| {
            entry
                .upgrade()
                .is_some_and(|entry| !entry.closed.load(Ordering::Acquire))
        });
        if entries.len() == CAPACITY {
            return Err(io::Error::new(
                io::ErrorKind::OutOfMemory,
                "native reactor registration limit",
            ));
        }
        let entry = Arc::new(Entry {
            fd,
            interest: AtomicU64::new(0),
            closed: AtomicBool::new(false),
            waiters: Mutex::new(Waiters::default()),
        });
        entries.push(Arc::downgrade(&entry));
        Ok(Arc::new(Registration {
            entry,
            shared: self.shared.clone(),
        }))
    }

    pub fn pair(&self) -> io::Result<(AsyncIo, AsyncIo)> {
        let mut pair = [0u64; 2];
        call(abi::LOCAL_PAIR, pair.as_mut_ptr() as u64, 0, 0)?;
        let (read, write) = (Fd(pair[0]), Fd(pair[1]));
        let read = AsyncIo {
            registration: self.register(read)?,
        };
        let write = AsyncIo {
            registration: self.register(write)?,
        };
        Ok((read, write))
    }

    pub(super) fn adopt(&self, fd: std::os::fd::OwnedFd) -> io::Result<AsyncIo> {
        use std::os::fd::IntoRawFd;
        Ok(AsyncIo {
            registration: self.register(Fd(fd.into_raw_fd() as u64))?,
        })
    }

    pub fn bind(&self, path: &str) -> io::Result<AsyncListener> {
        let fd = call(
            abi::LOCAL_LISTEN,
            path.as_ptr() as u64,
            path.len() as u64,
            4,
        )?;
        Ok(AsyncListener {
            registration: self.register(Fd(fd as u64))?,
        })
    }

    /// Synchronous local connection, like core's blocking platform::connect.
    pub fn connect(&self, path: &str) -> io::Result<AsyncIo> {
        let fd = call(
            abi::LOCAL_CONNECT,
            path.as_ptr() as u64,
            path.len() as u64,
            0,
        )?;
        Ok(AsyncIo {
            registration: self.register(Fd(fd as u64))?,
        })
    }
}

impl Drop for Reactor {
    fn drop(&mut self) {
        // Preserve an earlier native failure when shutdown races the poller.
        let _ = self.shared.error.compare_exchange(
            0,
            abi::BROKEN_PIPE as i32,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
        if let Err(error) = self.shared.wake() {
            eprintln!("native reactor shutdown wake failed: {error}");
            std::process::abort();
        }
        if let Some(worker) = self.worker.take() {
            worker.join().expect("native reactor worker panicked");
        }
    }
}

struct Registration {
    entry: Arc<Entry>,
    shared: Arc<Shared>,
}

impl Registration {
    fn arm(&self, cx: &Context<'_>, interest: u64) -> io::Result<()> {
        self.shared.check()?;
        let mut waiters = self.entry.waiters.lock().unwrap();
        let slot = if interest == abi::POLL_READ {
            &mut waiters.read
        } else {
            &mut waiters.write
        };
        *slot = Some(cx.waker().clone());
        self.entry.interest.fetch_or(interest, Ordering::Release);
        drop(waiters);
        self.shared.wake()
    }

    fn complete(&self, interest: u64) {
        self.entry.interest.fetch_and(!interest, Ordering::AcqRel);
        let mut waiters = self.entry.waiters.lock().unwrap();
        if interest == abi::POLL_READ {
            waiters.read = None;
        } else {
            waiters.write = None;
        }
    }

    fn poll_io(
        &self,
        cx: &Context<'_>,
        interest: u64,
        mut operation: impl FnMut() -> io::Result<usize>,
    ) -> Poll<io::Result<usize>> {
        if let Err(error) = self.shared.check() {
            return Poll::Ready(Err(error));
        }
        match operation() {
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
            result => {
                self.complete(interest);
                return Poll::Ready(result);
            }
        }
        if let Err(error) = self.arm(cx, interest) {
            return Poll::Ready(Err(error));
        }
        if let Err(error) = self.shared.check() {
            return Poll::Ready(Err(error));
        }
        // Close the readiness-registration race without blocking an executor.
        match operation() {
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => Poll::Pending,
            result => {
                self.complete(interest);
                Poll::Ready(result)
            }
        }
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        self.entry.closed.store(true, Ordering::Release);
        self.entry.interest.store(0, Ordering::Release);
        if let Err(error) = self.shared.wake() {
            eprintln!("native reactor unregister wake failed: {error}");
            std::process::abort();
        }
    }
}

fn notify(entry: &Entry, events: u64) {
    let invalid = events & abi::POLL_INVALID != 0;
    let readable = invalid || events & (abi::POLL_READ | abi::POLL_HUP) != 0;
    let writable = invalid || events & (abi::POLL_WRITE | abi::POLL_ERROR) != 0;
    let mut waiters = entry.waiters.lock().unwrap();
    let read = if readable { waiters.read.take() } else { None };
    let write = if writable { waiters.write.take() } else { None };
    let clear =
        (if readable { abi::POLL_READ } else { 0 }) | (if writable { abi::POLL_WRITE } else { 0 });
    entry.interest.fetch_and(!clear, Ordering::AcqRel);
    drop(waiters);
    for waiter in [read, write].into_iter().flatten() {
        waiter.wake();
    }
}

fn run(shared: Arc<Shared>) {
    while shared.check().is_ok() {
        let entries: Vec<_> = shared
            .entries()
            .into_iter()
            .filter(|entry| {
                !entry.closed.load(Ordering::Acquire) && entry.interest.load(Ordering::Acquire) != 0
            })
            .collect();
        let mut fds = vec![abi::PollFd {
            fd: shared.read_wake.0 as i64,
            events: abi::POLL_READ,
            revents: 0,
        }];
        fds.extend(entries.iter().map(|entry| abi::PollFd {
            fd: entry.fd.0 as i64,
            events: entry.interest.load(Ordering::Acquire),
            revents: 0,
        }));
        if let Err(error) = call(
            abi::FD_POLL,
            fds.as_mut_ptr() as u64,
            fds.len() as u64,
            (-1i64) as u64,
        ) {
            let code = error
                .raw_os_error()
                .expect("native poll returned non-native error");
            let _ = shared
                .error
                .compare_exchange(0, code, Ordering::AcqRel, Ordering::Acquire);
            break;
        }
        if fds[0].revents != 0 {
            let mut bytes = [0u8; 128];
            loop {
                match call(
                    abi::FD_READ,
                    shared.read_wake.0,
                    bytes.as_mut_ptr() as u64,
                    bytes.len() as u64,
                ) {
                    Ok(0) => {
                        shared
                            .error
                            .store(abi::BROKEN_PIPE as i32, Ordering::Release);
                        break;
                    }
                    Ok(_) => {}
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                    Err(error) => {
                        shared.error.store(
                            error.raw_os_error().expect("native wake read error"),
                            Ordering::Release,
                        );
                        break;
                    }
                }
            }
        }
        for (entry, event) in entries.iter().zip(&fds[1..]) {
            if event.revents != 0 {
                notify(entry, event.revents);
            }
        }
    }
    for entry in shared.entries() {
        notify(&entry, abi::POLL_READ | abi::POLL_WRITE);
    }
}

#[derive(Clone)]
pub struct AsyncIo {
    registration: Arc<Registration>,
}

impl AsyncIo {
    pub(super) fn check_local_peer(&self) -> io::Result<()> {
        self.registration.shared.check()?;
        super::native::check_local_peer(self.registration.entry.fd.0)
    }

    pub fn shutdown_write(&self) -> io::Result<()> {
        call(
            abi::LOCAL_SHUTDOWN,
            self.registration.entry.fd.0,
            abi::SHUTDOWN_WRITE,
            0,
        )
        .map(|_| ())
    }

    pub fn peer_read_closed(&self) -> io::Result<bool> {
        self.registration.shared.check()?;
        let mut poll = abi::PollFd {
            fd: self.registration.entry.fd.0 as i64,
            events: abi::POLL_WRITE,
            revents: 0,
        };
        call(abi::FD_POLL, (&raw mut poll) as u64, 1, 0)?;
        if poll.revents & abi::POLL_INVALID != 0 {
            return Err(io::Error::from_raw_os_error(abi::BAD_FD as i32));
        }
        Ok(poll.revents & abi::POLL_ERROR != 0)
    }
}

impl tokio::io::AsyncRead for AsyncIo {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if buf.remaining() == 0 {
            return Poll::Ready(Ok(()));
        }
        let bytes = buf.initialize_unfilled();
        match self.registration.poll_io(cx, abi::POLL_READ, || {
            call(
                abi::FD_READ,
                self.registration.entry.fd.0,
                bytes.as_mut_ptr() as u64,
                bytes.len() as u64,
            )
        }) {
            Poll::Ready(Ok(count)) => {
                buf.advance(count);
                Poll::Ready(Ok(()))
            }
            Poll::Ready(Err(error)) => Poll::Ready(Err(error)),
            Poll::Pending => Poll::Pending,
        }
    }
}

impl tokio::io::AsyncWrite for AsyncIo {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        if bytes.is_empty() {
            return Poll::Ready(Ok(0));
        }
        self.registration.poll_io(cx, abi::POLL_WRITE, || {
            call(
                abi::FD_WRITE,
                self.registration.entry.fd.0,
                bytes.as_ptr() as u64,
                bytes.len() as u64,
            )
        })
    }

    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(self.registration.shared.check())
    }

    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(
            self.registration
                .shared
                .check()
                .and_then(|()| self.shutdown_write()),
        )
    }
}

pub struct AsyncListener {
    registration: Arc<Registration>,
}

impl AsyncListener {
    pub async fn accept(&self, reactor: &Reactor) -> io::Result<AsyncIo> {
        let fd = std::future::poll_fn(|cx| {
            self.registration.poll_io(cx, abi::POLL_READ, || {
                call(abi::LOCAL_ACCEPT, self.registration.entry.fd.0, 0, 0)
            })
        })
        .await?;
        Ok(AsyncIo {
            registration: reactor.register(Fd(fd as u64))?,
        })
    }
}
