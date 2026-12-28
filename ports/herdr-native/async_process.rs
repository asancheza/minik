use super::native::call;
use super::reactor::{AsyncIo, Reactor};
use minik_abi as abi;
use std::ffi::OsStr;
use std::io;
use std::path::Path;
use std::pin::Pin;
use std::process::{ExitStatus, Stdio};
use std::sync::Arc;
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

pub struct Command {
    inner: std::process::Command,
    kill_on_drop: bool,
}

impl Command {
    pub fn new(program: impl AsRef<OsStr>) -> Self {
        Self {
            inner: std::process::Command::new(program),
            kill_on_drop: true,
        }
    }
    pub fn args<I, S>(&mut self, args: I) -> &mut Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        self.inner.args(args);
        self
    }
    pub fn current_dir(&mut self, directory: impl AsRef<Path>) -> &mut Self {
        self.inner.current_dir(directory);
        self
    }
    pub fn env_clear(&mut self) -> &mut Self {
        self.inner.env_clear();
        self
    }
    pub fn envs<I, K, V>(&mut self, environment: I) -> &mut Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: AsRef<OsStr>,
        V: AsRef<OsStr>,
    {
        self.inner.envs(environment);
        self
    }
    pub fn stdin(&mut self, stdio: Stdio) -> &mut Self {
        self.inner.stdin(stdio);
        self
    }
    pub fn stdout(&mut self, stdio: Stdio) -> &mut Self {
        self.inner.stdout(stdio);
        self
    }
    pub fn stderr(&mut self, stdio: Stdio) -> &mut Self {
        self.inner.stderr(stdio);
        self
    }
    pub fn kill_on_drop(&mut self, enabled: bool) -> &mut Self {
        self.kill_on_drop = enabled;
        self
    }
    pub fn spawn(&mut self) -> io::Result<Child> {
        if !self.kill_on_drop {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "native exec requires owned-child cleanup; use spawn_detached for services",
            ));
        }
        let reactor = Arc::new(Reactor::new()?);
        let inner = self.inner.spawn()?;
        // Own the child before adopting pipes, so every failure kills and reaps it.
        let mut child = Child {
            inner,
            stdin: None,
            stdout: None,
            stderr: None,
            status: None,
            kill_on_drop: true,
            reactor,
        };
        if let Some(pipe) = child.inner.stdin.take() {
            child.stdin = Some(ChildStdin {
                io: Some(child.reactor.adopt(pipe.into())?),
                _reactor: child.reactor.clone(),
            });
        }
        if let Some(pipe) = child.inner.stdout.take() {
            child.stdout = Some(ReadPipe {
                io: child.reactor.adopt(pipe.into())?,
                _reactor: child.reactor.clone(),
            });
        }
        if let Some(pipe) = child.inner.stderr.take() {
            child.stderr = Some(ReadPipe {
                io: child.reactor.adopt(pipe.into())?,
                _reactor: child.reactor.clone(),
            });
        }
        child.kill_on_drop = self.kill_on_drop;
        Ok(child)
    }
}

pub struct ReadPipe {
    io: AsyncIo,
    _reactor: Arc<Reactor>,
}
pub type ChildStdout = ReadPipe;
pub type ChildStderr = ReadPipe;

impl AsyncRead for ReadPipe {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.io).poll_read(cx, buf)
    }
}

pub struct ChildStdin {
    io: Option<AsyncIo>,
    _reactor: Arc<Reactor>,
}
impl AsyncWrite for ChildStdin {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        match self.io.as_mut() {
            Some(io) => Pin::new(io).poll_write(cx, bytes),
            None => Poll::Ready(Err(io::ErrorKind::BrokenPipe.into())),
        }
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.io.as_mut() {
            Some(io) => Pin::new(io).poll_flush(cx),
            None => Poll::Ready(Ok(())),
        }
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.io.take();
        Poll::Ready(Ok(()))
    }
}

pub struct Child {
    inner: std::process::Child,
    pub stdin: Option<ChildStdin>,
    pub stdout: Option<ChildStdout>,
    pub stderr: Option<ChildStderr>,
    status: Option<ExitStatus>,
    kill_on_drop: bool,
    reactor: Arc<Reactor>,
}
impl Child {
    pub fn id(&self) -> Option<u32> {
        self.status.is_none().then(|| self.inner.id())
    }
    fn has_exited(&self) -> io::Result<bool> {
        if self.status.is_some() {
            return Ok(true);
        }
        for index in 0.. {
            let mut info = abi::ProcessInfo::EMPTY;
            if call(abi::PROCESS_INFO, index, (&raw mut info) as u64, 0)? == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    "native child disappeared before wait",
                ));
            }
            if info.pid == u64::from(self.inner.id()) {
                return Ok(info.state == 4);
            }
        }
        unreachable!()
    }
    pub async fn wait(&mut self) -> io::Result<ExitStatus> {
        if let Some(status) = self.status {
            return Ok(status);
        }
        self.stdin.take();
        while !self.has_exited()? {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        loop {
            match self.inner.wait() {
                Ok(status) => {
                    self.status = Some(status);
                    return Ok(status);
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {
                    tokio::task::yield_now().await
                }
                Err(error) => return Err(error),
            }
        }
    }
    pub fn start_kill(&mut self) -> io::Result<()> {
        self.inner.kill()
    }
}
impl Drop for Child {
    fn drop(&mut self) {
        if self.kill_on_drop && self.status.is_none() {
            self.stdin.take();
            self.stdout.take();
            self.stderr.take();
            if let Err(error) = self.inner.kill() {
                eprintln!("native exec cleanup kill failed: {error}");
            }
            loop {
                match self.inner.wait() {
                    Ok(_) => break,
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    Err(error) => {
                        eprintln!("native exec cleanup wait failed: {error}");
                        break;
                    }
                }
            }
        }
    }
}

pub async fn exited(child: &mut Child) {
    while !child
        .has_exited()
        .expect("native exec exit observation failed")
    {
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
}
pub fn exec_group(command: &mut Command) {
    command.inner.new_session(true);
}
#[derive(Clone)]
pub struct ExecGroup(u32);
impl ExecGroup {
    pub fn new(child: &Child) -> io::Result<Self> {
        let pid = child
            .id()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "exec already reaped"))?;
        let mut info = abi::SessionInfo::default();
        call(
            abi::PROCESS_SESSION,
            1,
            u64::from(pid),
            (&raw mut info) as u64,
        )?;
        if info.group != u64::from(pid) || info.session != u64::from(pid) || info.tty != 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "native exec is not independently contained",
            ));
        }
        Ok(Self(pid))
    }
    pub fn end(&self) {
        self.signal(abi::SIGNAL_TERM);
    }
    pub fn kill(&self) {
        self.signal(abi::SIGNAL_KILL);
    }
    fn signal(&self, signal: u64) {
        if let Err(error) = call(abi::PROCESS_SIGNAL, (-i64::from(self.0)) as u64, signal, 0)
            && error.raw_os_error() != Some(abi::NO_PROCESS as i32)
        {
            eprintln!("native exec group signal failed: {error}");
        }
    }
}
