//! portable-pty's native Minik backend, using the shared PTY/process ABI.
#[path = "minik-native.rs"]
#[allow(dead_code)]
mod native;
use self::native::{Fd, call};
use crate::{
    Child, ChildKiller, CommandBuilder, ExitStatus, MasterPty, PtyPair, PtySize, PtySystem,
    SlavePty,
};
use minik_abi as abi;
use std::convert::TryFrom;
use std::fmt;
use std::io::{self, Read, Write};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::collections::BTreeMap;

#[derive(Default)]
pub struct MinikPtySystem;

pub(crate) fn signal_child(pid: u32) -> io::Result<()> {
    call(abi::PROCESS_SIGNAL, u64::from(pid), abi::SIGNAL_HUP, 0).map(|_| ())
}

struct Master {
    fd: Arc<Fd>,
    writer_taken: Mutex<bool>,
}

struct Slave(Fd, Weak<Fd>);
struct Reader(Arc<Fd>);
struct Writer(Arc<Fd>);
static OWNED_TERMINALS: Mutex<BTreeMap<u32, Weak<Fd>>> = Mutex::new(BTreeMap::new());

pub(crate) fn foreground_group(pid: u32) -> io::Result<Option<u32>> {
    let mut terminals = OWNED_TERMINALS.lock().expect("Minik terminal registry poisoned");
    terminals.retain(|_, terminal| terminal.strong_count() != 0);
    let Some(fd) = terminals.get(&pid).and_then(Weak::upgrade) else { return Ok(None); };
    drop(terminals);
    let group = call(abi::TTY_CONTROL, fd.0, 1, 0)?;
    u32::try_from(group).map(|group| (group != 0).then_some(group))
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

fn poll(fd: u64, events: u64) -> io::Result<()> {
    let mut descriptor = abi::PollFd {
        fd: fd as i64,
        events,
        revents: 0,
    };
    call(abi::FD_POLL, (&raw mut descriptor) as u64, 1, u64::MAX)?;
    if descriptor.revents & abi::POLL_INVALID != 0 {
        return Err(io::Error::from_raw_os_error(abi::BAD_FD as i32));
    }
    Ok(())
}

impl Read for Reader {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        if bytes.is_empty() {
            return Ok(0);
        }
        loop {
            poll(self.0.0, abi::POLL_READ)?;
            match call(
                abi::FD_READ,
                self.0.0,
                bytes.as_mut_ptr() as u64,
                bytes.len() as u64,
            ) {
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => continue,
                Err(error) if error.raw_os_error() == Some(abi::TTY_HANGUP as i32) => return Ok(0),
                result => return result,
            }
        }
    }
}

impl Write for Writer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.is_empty() {
            return Ok(0);
        }
        loop {
            poll(self.0.0, abi::POLL_WRITE)?;
            match call(
                abi::FD_WRITE,
                self.0.0,
                bytes.as_ptr() as u64,
                bytes.len() as u64,
            ) {
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => continue,
                result => return result,
            }
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        if let Err(error) = self.write_all(b"\n\x04") {
            if error.raw_os_error() != Some(abi::TTY_HANGUP as i32) {
                eprintln!("Minik PTY writer EOF delivery failed: {error}");
            }
        }
    }
}

impl PtySystem for MinikPtySystem {
    fn openpty(&self, size: PtySize) -> anyhow::Result<PtyPair> {
        let mut pair = abi::PtyPair::default();
        call(abi::PTY_OPEN, (&raw mut pair) as u64, 0, 0)?;
        let master = Master {
            fd: Arc::new(Fd(pair.master)),
            writer_taken: Mutex::new(false),
        };
        let slave = Slave(Fd(pair.slave), Arc::downgrade(&master.fd));
        call(abi::FD_FLAGS, pair.master, abi::FD_NONBLOCK, 1)?;
        master.resize(size)?;
        Ok(PtyPair {
            slave: Box::new(slave),
            master: Box::new(master),
        })
    }
}

impl MasterPty for Master {
    fn resize(&self, size: PtySize) -> anyhow::Result<()> {
        let size = abi::WinSize {
            rows: size.rows,
            cols: size.cols,
            xpixel: size.pixel_width,
            ypixel: size.pixel_height,
        };
        call(abi::TTY_SIZE_SET, self.fd.0, (&raw const size) as u64, 0)?;
        Ok(())
    }
    fn get_size(&self) -> anyhow::Result<PtySize> {
        let mut size = abi::WinSize::default();
        call(abi::TTY_SIZE_GET, self.fd.0, (&raw mut size) as u64, 0)?;
        Ok(PtySize {
            rows: size.rows,
            cols: size.cols,
            pixel_width: size.xpixel,
            pixel_height: size.ypixel,
        })
    }
    fn try_clone_reader(&self) -> anyhow::Result<Box<dyn Read + Send>> {
        Ok(Box::new(Reader(self.fd.clone())))
    }
    fn take_writer(&self) -> anyhow::Result<Box<dyn Write + Send>> {
        let mut taken = self
            .writer_taken
            .lock()
            .expect("Minik PTY writer lock poisoned");
        anyhow::ensure!(!*taken, "cannot take writer more than once");
        *taken = true;
        Ok(Box::new(Writer(self.fd.clone())))
    }
}

type Outcome = Result<abi::WaitStatus, (Option<i32>, io::ErrorKind, String)>;
struct Completion {
    status: Mutex<Option<Outcome>>,
    changed: Condvar,
}

impl Completion {
    fn status(&self, block: bool) -> io::Result<Option<ExitStatus>> {
        let mut status = self
            .status
            .lock()
            .expect("Minik child status lock poisoned");
        while block && status.is_none() {
            status = self
                .changed
                .wait(status)
                .expect("Minik child status lock poisoned");
        }
        status
            .as_ref()
            .map(|result| match result {
                Ok(status) => match status.kind {
                    abi::WAIT_EXITED if status.status <= 255 && status.detail == 0 => {
                        Ok(ExitStatus::with_exit_code(status.status as u32))
                    }
                    abi::WAIT_SIGNALED
                        if (1..=28).contains(&status.detail)
                            && status.status == 128 + status.detail =>
                    {
                        Ok(ExitStatus::with_signal(&format!(
                            "Minik signal {}",
                            status.detail
                        )))
                    }
                    abi::WAIT_FAULTED => Err(io::Error::other(format!(
                        "Minik child fault {}",
                        status.detail
                    ))),
                    _ => Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "invalid Minik child status",
                    )),
                },
                Err((Some(code), _, _)) => Err(io::Error::from_raw_os_error(*code)),
                Err((None, kind, message)) => Err(io::Error::new(*kind, message.clone())),
            })
            .transpose()
    }
}

struct Process {
    pid: u32,
    completion: Arc<Completion>,
}
impl fmt::Debug for Process {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MinikChild")
            .field("pid", &self.pid)
            .finish()
    }
}
impl ChildKiller for Process {
    fn kill(&mut self) -> io::Result<()> {
        if self.completion.status(false)?.is_none() {
            call(abi::PROCESS_SIGNAL, u64::from(self.pid), abi::SIGNAL_HUP, 0)?;
            for attempt in 0..5 {
                if attempt > 0 {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                if self.completion.status(false)?.is_some() {
                    return Ok(());
                }
            }
            call(
                abi::PROCESS_SIGNAL,
                u64::from(self.pid),
                abi::SIGNAL_KILL,
                0,
            )?;
        }
        Ok(())
    }
    fn clone_killer(&self) -> Box<dyn ChildKiller + Send + Sync> {
        Box::new(Self {
            pid: self.pid,
            completion: self.completion.clone(),
        })
    }
}
impl Child for Process {
    fn process_id(&self) -> Option<u32> {
        Some(self.pid)
    }
    fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        self.completion.status(false)
    }
    fn wait(&mut self) -> io::Result<ExitStatus> {
        self.completion
            .status(true)?
            .ok_or_else(|| io::Error::other("missing Minik child status"))
    }
}

impl SlavePty for Slave {
    fn spawn_command(
        &self,
        command: CommandBuilder,
    ) -> anyhow::Result<Box<dyn Child + Send + Sync>> {
        anyhow::ensure!(
            command.get_controlling_tty(),
            "Minik PTY spawn requires a controlling terminal"
        );
        let defaults = if command.is_default_prog() {
            let shell = match std::env::var("SHELL") {
                Ok(shell) => shell,
                Err(std::env::VarError::NotPresent) => "/bin/sh".into(),
                Err(error) => return Err(error.into()),
            };
            vec![shell.into()]
        } else {
            Vec::new()
        };
        let arguments = if command.is_default_prog() {
            &defaults
        } else {
            command.get_argv()
        };
        let mut argv = abi::ArgVector::EMPTY;
        for argument in arguments {
            let text = argument
                .to_str()
                .ok_or_else(|| anyhow::anyhow!("Minik argv requires UTF-8"))?;
            argv.push(text, abi::MAX_ARGC)
                .map_err(|code| io::Error::from_raw_os_error(code as i32))?;
        }
        let program = arguments[0]
            .to_str()
            .ok_or_else(|| anyhow::anyhow!("invalid executable"))?;
        let mut environment = Box::new(abi::EnvVectorExt::EMPTY);
        for (key, value) in command.minik_environment()? {
            environment
                .set(&key, Some(&value))
                .map_err(|code| io::Error::from_raw_os_error(code as i32))?;
        }
        let inherited = std::env::current_dir()?;
        let cwd = command
            .get_cwd()
            .map(|path| path.as_os_str())
            .unwrap_or(inherited.as_os_str())
            .to_str()
            .ok_or_else(|| anyhow::anyhow!("Minik cwd requires UTF-8"))?;
        let request = abi::PtySpawn {
            program: program.as_ptr() as u64,
            program_len: program.len() as u64,
            command: program.as_ptr() as u64,
            command_len: program.len() as u64,
            argv: (&raw const argv) as u64,
            environment: environment.as_ref() as *const _ as u64,
            cwd: cwd.as_ptr() as u64,
            cwd_len: cwd.len() as u64,
            slave: self.0.0,
        };
        let raw_pid = call(abi::SPAWN_PTY_EXT, (&raw const request) as u64, 0, 0)? as u64;
        let pid = match u32::try_from(raw_pid) {
            Ok(pid) => pid,
            Err(error) => {
                call(abi::PROCESS_SIGNAL, raw_pid, abi::SIGNAL_KILL, 0)?;
                let mut status = abi::WaitStatus::default();
                call(abi::WAIT_EXT, raw_pid, (&raw mut status) as u64, 0)?;
                return Err(error.into());
            }
        };
        let completion = Arc::new(Completion {
            status: Mutex::new(None),
            changed: Condvar::new(),
        });
        let worker = completion.clone();
        if let Err(error) = std::thread::Builder::new().spawn(move || {
            let mut status = abi::WaitStatus::default();
            let result = call(abi::WAIT_EXT, u64::from(pid), (&raw mut status) as u64, 0)
                .map(|_| status)
                .map_err(|error| (error.raw_os_error(), error.kind(), error.to_string()));
            *worker
                .status
                .lock()
                .expect("Minik child status lock poisoned") = Some(result);
            worker.changed.notify_all();
        }) {
            call(abi::PROCESS_SIGNAL, u64::from(pid), abi::SIGNAL_KILL, 0)?;
            let mut status = abi::WaitStatus::default();
            call(abi::WAIT_EXT, u64::from(pid), (&raw mut status) as u64, 0)?;
            return Err(error.into());
        }
        let mut terminals = OWNED_TERMINALS.lock().expect("Minik terminal registry poisoned");
        terminals.retain(|_, terminal| terminal.strong_count() != 0);
        terminals.insert(pid, self.1.clone());
        Ok(Box::new(Process { pid, completion }))
    }
}
