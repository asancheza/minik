#![no_main]
#![feature(minik_process)]

#[path = "native.rs"]
#[allow(dead_code)]
mod native;

use minik_abi as abi;
use std::{
    io::{self, IsTerminal, Read, Write},
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
    process::{Child, Command, Stdio},
};

struct TerminalMode {
    flags: usize,
}

impl TerminalMode {
    fn enter() -> io::Result<Self> {
        if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "tui-terminal requires a real native terminal on stdin and stdout",
            ));
        }
        let flags = native::call(abi::FD_FLAGS, 0, 0, 0)?;
        crossterm::terminal::enable_raw_mode()?;
        let mode = Self { flags };
        native::call(abi::FD_FLAGS, 0, flags as u64 | abi::FD_NONBLOCK, 1)?;
        Ok(mode)
    }
}

impl Drop for TerminalMode {
    fn drop(&mut self) {
        if let Err(error) = native::call(abi::FD_FLAGS, 0, self.flags as u64, 1) {
            eprintln!("tui-terminal: restoring input flags failed: {error}");
        }
        if let Err(error) = crossterm::terminal::disable_raw_mode() {
            eprintln!("tui-terminal: restoring terminal mode failed: {error}");
        }
    }
}

struct Client(Option<Child>);

impl Drop for Client {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            match child.try_wait() {
                Ok(Some(_)) => return,
                Ok(None) => {}
                Err(error) => eprintln!("tui-terminal: observing client failed: {error}"),
            }
            if let Err(error) = child.kill() {
                eprintln!("tui-terminal: terminating client failed: {error}");
            }
            if let Err(error) = child.wait() {
                eprintln!("tui-terminal: reaping client failed: {error}");
            }
        }
    }
}

fn resize(master: u64, size: (u16, u16)) -> io::Result<()> {
    let dimensions = abi::WinSize {
        cols: size.0,
        rows: size.1,
        ..abi::WinSize::default()
    };
    native::call(abi::TTY_SIZE_SET, master, (&raw const dimensions) as u64, 0)?;
    Ok(())
}

fn run() -> io::Result<i32> {
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    let Some(program) = arguments.first() else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "usage: tui-terminal ORIGINAL_TUI [arguments]",
        ));
    };
    let mode = TerminalMode::enter()?;
    let mut descriptors = [0u64; 2];
    native::call(abi::PTY_OPEN, descriptors.as_mut_ptr() as u64, 0, 0)?;
    let mut master = std::fs::File::from(unsafe { OwnedFd::from_raw_fd(descriptors[0] as i32) });
    let slave = std::fs::File::from(unsafe { OwnedFd::from_raw_fd(descriptors[1] as i32) });
    let mut size = crossterm::terminal::size()?;
    resize(descriptors[0], size)?;
    native::call(abi::FD_FLAGS, descriptors[0], abi::FD_NONBLOCK, 1)?;
    let child = Command::new(program)
        .args(&arguments[1..])
        .new_session(true)
        .private_native(true)
        .stdin(Stdio::from(slave.try_clone()?))
        .stdout(Stdio::from(slave.try_clone()?))
        .stderr(Stdio::from(slave))
        .spawn()?;
    let mut client = Client(Some(child));
    let mut pending = Vec::new();
    let mut sent = 0;
    let mut input_open = true;
    let mut output_open = true;
    let mut status = None;
    let mut buffer = [0; 4096];
    let mut stdin = io::stdin().lock();
    let mut stdout = io::stdout().lock();
    while output_open || status.is_none() {
        let mut poll = [
            abi::PollFd {
                fd: 0,
                events: if input_open && pending.len() - sent < 65536 {
                    abi::POLL_READ
                } else {
                    0
                },
                revents: 0,
            },
            abi::PollFd {
                fd: master.as_raw_fd().into(),
                events: abi::POLL_READ
                    | if sent < pending.len() {
                        abi::POLL_WRITE
                    } else {
                        0
                    },
                revents: 0,
            },
        ];
        native::call(abi::FD_POLL, poll.as_mut_ptr() as u64, 2, 20)?;
        if poll.iter().any(|fd| fd.revents & abi::POLL_INVALID != 0) {
            return Err(io::Error::from(io::ErrorKind::BrokenPipe));
        }
        if input_open && pending.len() - sent < 65536 {
            let capacity = buffer.len().min(65536 - (pending.len() - sent));
            match stdin.read(&mut buffer[..capacity]) {
                Ok(0) => {
                    input_open = false;
                    if status.is_none() {
                        return Err(io::Error::new(
                            io::ErrorKind::UnexpectedEof,
                            "outer terminal closed while original TUI was running",
                        ));
                    }
                }
                Ok(count) => {
                    pending.drain(..sent);
                    sent = 0;
                    pending.extend_from_slice(&buffer[..count]);
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                Err(error) => return Err(error),
            }
        }
        if sent < pending.len() {
            match master.write(&pending[sent..]) {
                Ok(0) => return Err(io::Error::from(io::ErrorKind::WriteZero)),
                Ok(count) => sent += count,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                Err(error) => return Err(error),
            }
        }
        if output_open {
            match master.read(&mut buffer) {
                Ok(0) => output_open = false,
                Ok(count) => {
                    stdout.write_all(&buffer[..count])?;
                    stdout.flush()?;
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                Err(error) => return Err(error),
            }
        }
        if status.is_none() {
            status = client
                .0
                .as_mut()
                .expect("owned original client")
                .try_wait()?;
        }
        let current_size = crossterm::terminal::size()?;
        if current_size != size {
            resize(descriptors[0], current_size)?;
            size = current_size;
        }
    }
    let status = status.expect("observed client exit");
    client.0.take();
    drop(stdout);
    drop(stdin);
    drop(master);
    drop(mode);
    status
        .code()
        .ok_or_else(|| io::Error::other(format!("original TUI did not exit normally: {status}")))
}

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    let status = match run() {
        Ok(status) => status,
        Err(error) => {
            eprintln!("tui-terminal: {error}");
            1
        }
    };
    std::process::exit(status)
}
