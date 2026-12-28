//! Native PTY prerequisite for the pinned herdr-core platform interface.
//! This is not a complete platform backend or a standalone replacement core.

use super::native::{Fd, call};
use minik_abi as abi;
use std::collections::BTreeMap;
use std::io::{self, Read, Write};
use std::sync::Arc;

fn vector_error(code: i64) -> io::Error {
    io::Error::from_raw_os_error(code as i32)
}

pub struct Pty {
    master: Arc<Fd>,
    stop: Arc<Fd>,
    _stop_sender: Fd,
}

pub struct PtyIo {
    master: Arc<Fd>,
    stop: Arc<Fd>,
}

pub struct Process {
    pid: u32,
    status: Option<abi::WaitStatus>,
}

impl Process {
    pub fn id(&self) -> u32 {
        self.pid
    }

    pub fn session(&self) -> io::Result<abi::SessionInfo> {
        let mut info = abi::SessionInfo::default();
        call(
            abi::PROCESS_SESSION,
            1,
            u64::from(self.pid),
            (&raw mut info) as u64,
        )?;
        Ok(info)
    }
}

pub fn spawn_pty(
    argv: &[String],
    env: &BTreeMap<String, String>,
    cwd: &str,
    cols: u16,
    rows: u16,
) -> io::Result<(Pty, Process)> {
    let program = argv
        .first()
        .filter(|program| !program.is_empty())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "empty executable"))?;
    let mut args = abi::ArgVector::EMPTY;
    for argument in argv {
        args.push(argument, abi::MAX_ARGC).map_err(vector_error)?;
    }
    let mut environment = abi::EnvVectorExt::EMPTY;
    for (name, value) in env {
        environment.set(name, Some(value)).map_err(vector_error)?;
    }
    let mut pair = abi::PtyPair::default();
    call(abi::PTY_OPEN, (&raw mut pair) as u64, 0, 0)?;
    let master = Arc::new(Fd(pair.master));
    let slave = Fd(pair.slave);
    call(abi::FD_FLAGS, master.0, abi::FD_NONBLOCK, 1)?;
    let mut cancellation = [0u64; 2];
    call(abi::FD_PIPE, cancellation.as_mut_ptr() as u64, 0, 0)?;
    let pty = Pty {
        master,
        stop: Arc::new(Fd(cancellation[0])),
        _stop_sender: Fd(cancellation[1]),
    };
    pty.resize(cols, rows)?;
    let request = abi::PtySpawn {
        program: program.as_ptr() as u64,
        program_len: program.len() as u64,
        command: program.as_ptr() as u64,
        command_len: program.len() as u64,
        argv: (&raw const args) as u64,
        environment: (&raw const environment) as u64,
        cwd: cwd.as_ptr() as u64,
        cwd_len: cwd.len() as u64,
        slave: slave.0,
    };
    let pid = call(abi::SPAWN_PTY_EXT, (&raw const request) as u64, 0, 0)? as u64;
    let pid = match u32::try_from(pid) {
        Ok(pid) => pid,
        Err(_) => {
            call(abi::PROCESS_SIGNAL, pid, abi::SIGNAL_KILL, 0)?;
            call(abi::WAIT, pid, 0, 0)?;
            return Err(io::Error::other(
                "native child ID exceeds Herdr's u32 protocol",
            ));
        }
    };
    Ok((pty, Process { pid, status: None }))
}

impl Pty {
    pub fn reader(&self) -> io::Result<PtyIo> {
        // Share ownership of the real OFDs without exhausting Minik's fd slots.
        Ok(PtyIo {
            master: self.master.clone(),
            stop: self.stop.clone(),
        })
    }

    pub fn writer(&self) -> io::Result<PtyIo> {
        self.reader()
    }

    pub fn resize(&self, cols: u16, rows: u16) -> io::Result<()> {
        let size = abi::WinSize {
            rows,
            cols,
            xpixel: 0,
            ypixel: 0,
        };
        call(
            abi::TTY_SIZE_SET,
            self.master.0,
            (&raw const size) as u64,
            0,
        )?;
        Ok(())
    }

    pub fn set_termios(&self, termios: abi::Termios) -> io::Result<()> {
        call(abi::TTY_SET, self.master.0, (&raw const termios) as u64, 0)?;
        Ok(())
    }

    pub fn termios(&self) -> io::Result<abi::Termios> {
        let mut termios = abi::Termios::default();
        call(abi::TTY_GET, self.master.0, (&raw mut termios) as u64, 0)?;
        Ok(termios)
    }

    pub fn foreground(&self) -> io::Result<i32> {
        let group = call(abi::TTY_CONTROL, self.master.0, 1, 0)?;
        i32::try_from(group)
            .map_err(|_| io::Error::other("native group exceeds Herdr's i32 interface"))
    }

    pub fn signal(&self, pid: u32, signal: i32) -> io::Result<()> {
        if pid == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "zero terminal pid",
            ));
        }
        if !(1..64).contains(&signal) || abi::SIGNAL_SUPPORTED & (1u64 << signal) == 0 {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "native stopped/continued jobs and this signal are unsupported",
            ));
        }
        let foreground = self.foreground()?;
        let group = i64::from(pid);
        call(abi::PROCESS_SIGNAL, (-group) as u64, signal as u64, 0)?;
        if foreground > 0 && i64::from(foreground) != group {
            call(
                abi::PROCESS_SIGNAL,
                (-i64::from(foreground)) as u64,
                signal as u64,
                0,
            )?;
        }
        Ok(())
    }

    pub fn hang_up(&self, pid: u32, still_open: bool) -> io::Result<()> {
        if pid == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "zero terminal pid",
            ));
        }
        if !still_open {
            return Ok(());
        }
        let foreground = self.foreground()?;
        let mut failure = None;
        for (index, group) in [i64::from(pid), i64::from(foreground)]
            .into_iter()
            .enumerate()
        {
            if group <= 0 || (index == 1 && group == i64::from(pid)) {
                continue;
            }
            if let Err(error) = call(abi::PROCESS_SIGNAL, (-group) as u64, abi::SIGNAL_HUP, 0) {
                if error.raw_os_error() == Some(abi::NO_PROCESS as i32) {
                    continue;
                }
                if failure.is_some() {
                    eprintln!("Minik additional terminal hangup failed: {error}");
                } else {
                    failure = Some(error);
                }
            }
        }
        failure.map_or(Ok(()), Err)
    }
}

impl PtyIo {
    fn ready(&self, events: u64) -> io::Result<bool> {
        let mut fds = [
            abi::PollFd {
                fd: self.master.0 as i64,
                events,
                revents: 0,
            },
            abi::PollFd {
                fd: self.stop.0 as i64,
                events: abi::POLL_READ,
                revents: 0,
            },
        ];
        call(abi::FD_POLL, fds.as_mut_ptr() as u64, 2, (-1i64) as u64)?;
        if fds.iter().any(|fd| fd.revents & abi::POLL_INVALID != 0) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid native PTY fd",
            ));
        }
        if fds[1].revents != 0 {
            return Ok(false);
        }
        if fds[0].revents & abi::POLL_ERROR != 0 {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        Ok(true)
    }
}

impl Read for PtyIo {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        loop {
            if !self.ready(abi::POLL_READ)? {
                return Ok(0);
            }
            match call(
                abi::FD_READ,
                self.master.0,
                buf.as_mut_ptr() as u64,
                buf.len() as u64,
            ) {
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => continue,
                result => return result,
            }
        }
    }
}

impl Write for PtyIo {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        loop {
            if !self.ready(abi::POLL_WRITE)? {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            match call(
                abi::FD_WRITE,
                self.master.0,
                buf.as_ptr() as u64,
                buf.len() as u64,
            ) {
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => continue,
                result => return result,
            }
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        // Native writes enqueue immediately; no userspace output buffer exists.
        Ok(())
    }
}

pub fn wait(child: &mut Process) -> io::Result<(Option<i32>, Option<i32>)> {
    let status = match child.status {
        Some(status) => status,
        None => {
            let mut status = abi::WaitStatus::default();
            call(
                abi::WAIT_EXT,
                u64::from(child.pid),
                (&raw mut status) as u64,
                0,
            )?;
            child.status = Some(status);
            status
        }
    };
    match status.kind {
        abi::WAIT_EXITED if status.status <= 255 && status.detail == 0 => {
            Ok((Some(status.status as i32), None))
        }
        abi::WAIT_SIGNALED
            if (1..=28).contains(&status.detail) && status.status == 128 + status.detail =>
        {
            Ok((None, Some(status.detail as i32)))
        }
        abi::WAIT_FAULTED if status.detail <= 31 && status.status == 128 + status.detail => {
            Err(io::Error::other(format!(
                "native child terminated by x86 exception {} (status {}), not a POSIX signal",
                status.detail, status.status
            )))
        }
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid native WAIT_EXT record",
        )),
    }
}
