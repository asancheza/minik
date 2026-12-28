//! Original attach-console surface over Minik descriptors and notifications.
use super::native::call;
use minik_abi as abi;
use std::fs::File;
use std::io::{self, Write};
use std::mem::ManuallyDrop;
use std::os::fd::FromRawFd;
use std::sync::atomic::{AtomicBool, Ordering};

const END_SIGNALS: u64 = (1 << abi::SIGNAL_TERM) | (1 << abi::SIGNAL_HUP) | (1 << abi::SIGNAL_INT);
static TERMINATED: AtomicBool = AtomicBool::new(false);

pub fn catch_termination() {
    call(abi::SIGNAL_MASK, END_SIGNALS, 0, 0)
        .expect("Minik cannot install attach termination notifications");
}

pub fn terminated() -> bool {
    if !TERMINATED.load(Ordering::Acquire)
        && call(abi::SIGNAL_TAKE, 0, 0, 0)
            .expect("Minik cannot read attach termination notifications") as u64
            & END_SIGNALS
            != 0
    {
        TERMINATED.store(true, Ordering::Release);
    }
    TERMINATED.load(Ordering::Acquire)
}

enum SavedMode {
    Pty(abi::Termios, u64),
    Console(u64),
    NotTerminal,
}

pub struct RawMode(SavedMode);

impl RawMode {
    pub fn enter() -> Self {
        Self::try_enter().expect("Minik cannot enter attach raw mode")
    }

    pub fn try_enter() -> io::Result<Self> {
        let mut saved = abi::Termios::default();
        match call(abi::TTY_GET, 0, (&raw mut saved) as u64, 0) {
            Ok(_) => {
                let flags = call(abi::FD_FLAGS, 0, 0, 0)? as u64;
                let raw = abi::Termios::RAW;
                call(abi::TTY_SET, 0, (&raw const raw) as u64, 0)?;
                let guard = Self(SavedMode::Pty(saved, flags));
                call(abi::FD_FLAGS, 0, flags | abi::FD_NONBLOCK, 1)?;
                Ok(guard)
            }
            Err(error) if error.raw_os_error() == Some(abi::NOT_TTY as i32) => {
                if call(abi::FD_CONSOLE, 0, 0, 0)? == 0 {
                    return Ok(Self(SavedMode::NotTerminal));
                }
                let mut info = abi::TerminalInfo::default();
                call(abi::TERMINAL_INFO, (&raw mut info) as u64, 0, 0)?;
                call(abi::TERMINAL_MODE, abi::TERMINAL_RAW, 0, 0)?;
                Ok(Self(SavedMode::Console(info.mode)))
            }
            Err(error) => Err(error),
        }
    }
}

impl Drop for RawMode {
    fn drop(&mut self) {
        match self.0 {
            SavedMode::Pty(saved, flags) => {
                if let Err(error) = call(abi::TTY_SET, 0, (&raw const saved) as u64, 0) {
                    eprintln!("Minik attach termios restoration failed: {error}");
                }
                if let Err(error) = call(abi::FD_FLAGS, 0, flags, 1) {
                    eprintln!("Minik attach descriptor restoration failed: {error}");
                }
            }
            SavedMode::Console(mode) => {
                if let Err(error) = call(abi::TERMINAL_MODE, mode, 0, 0) {
                    eprintln!("Minik attach console restoration failed: {error}");
                }
            }
            SavedMode::NotTerminal => {}
        }
    }
}

pub fn stdin() -> ManuallyDrop<File> {
    ManuallyDrop::new(unsafe { File::from_raw_fd(0) })
}

pub fn stdout() -> ManuallyDrop<File> {
    ManuallyDrop::new(unsafe { File::from_raw_fd(1) })
}

pub fn out(bytes: &[u8]) {
    if let Err(error) = stdout().write_all(bytes) {
        eprintln!("Minik attach output failed: {error}");
    }
}

pub fn try_window_size() -> io::Result<(u16, u16)> {
    let mut size = abi::WinSize::default();
    match call(abi::TTY_SIZE_GET, 1, (&raw mut size) as u64, 0) {
        Ok(_) => {}
        Err(error) if error.raw_os_error() == Some(abi::NOT_TTY as i32) => {
            call(abi::TTY_SIZE_GET, 0, (&raw mut size) as u64, 0)?;
        }
        Err(error) => return Err(error),
    }
    if size.cols == 0 || size.rows == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Minik terminal has zero geometry",
        ));
    }
    Ok((size.cols, size.rows))
}

pub fn window_size() -> (u16, u16) {
    try_window_size().expect("Minik attach requires real PTY geometry")
}

pub fn try_read_stdin(ms: i32) -> io::Result<Option<Vec<u8>>> {
    if ms < -1 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid Minik stdin timeout",
        ));
    }
    if terminated() {
        return Ok(Some(Vec::new()));
    }
    let mut poll = abi::PollFd {
        fd: 0,
        events: abi::POLL_READ,
        revents: 0,
    };
    match call(abi::FD_POLL, (&raw mut poll) as u64, 1, ms as i64 as u64) {
        Ok(0) => return Ok(Some(Vec::new())),
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::Interrupted => {
            terminated();
            return Ok(Some(Vec::new()));
        }
        Err(error) => return Err(error),
    }
    if poll.revents & abi::POLL_INVALID != 0 {
        return Err(io::Error::from_raw_os_error(abi::BAD_FD as i32));
    }
    let mut bytes = vec![0u8; 4096];
    match call(
        abi::FD_READ,
        0,
        bytes.as_mut_ptr() as u64,
        bytes.len() as u64,
    ) {
        Ok(0) => Ok(None),
        Ok(count) if count <= bytes.len() => {
            bytes.truncate(count);
            Ok(Some(bytes))
        }
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid Minik stdin read count",
        )),
        Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(Some(Vec::new())),
        Err(error) if error.raw_os_error() == Some(abi::TTY_HANGUP as i32) => Ok(None),
        Err(error) => Err(error),
    }
}

pub fn read_stdin(ms: i32) -> Option<Vec<u8>> {
    match try_read_stdin(ms) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("Minik attach input failed: {error}");
            None
        }
    }
}
