//! Native PTY backend for the original crossterm ANSI event parser.
use std::io;
#[cfg(feature = "events")]
use std::io::Write;
use std::sync::Mutex;
#[cfg(feature = "events")]
use std::time::{Duration, Instant};

#[cfg(feature = "events")]
use crate::event::sys::ansi::parse::parse_event;
#[cfg(feature = "events")]
use crate::event::{Event, InternalEvent, source::EventSource};
use minik_abi as abi;
#[cfg(feature = "events")]
use std::collections::VecDeque;

fn call(number: u64, first: u64, second: u64, third: u64) -> io::Result<u64> {
    let result: i64;
    unsafe {
        std::arch::asm!(
            "int 0x80", inlateout("rax") number as i64 => result,
            in("rdi") first, in("rsi") second, in("rdx") third,
            in("r10") 0u64,
            options(nostack),
        );
    }
    if result < 0 {
        Err(io::Error::from_raw_os_error(result as i32))
    } else {
        Ok(result as u64)
    }
}

static SAVED: Mutex<Option<abi::Termios>> = Mutex::new(None);

pub(crate) fn is_raw_mode_enabled() -> bool {
    SAVED
        .lock()
        .expect("Minik raw-mode lock poisoned")
        .is_some()
}

pub(crate) fn enable_raw_mode() -> io::Result<()> {
    let mut saved = SAVED.lock().expect("Minik raw-mode lock poisoned");
    if saved.is_none() {
        let mut original = abi::Termios::default();
        call(abi::TTY_GET, 0, (&raw mut original) as u64, 0)?;
        let raw = abi::Termios::RAW;
        call(abi::TTY_SET, 0, (&raw const raw) as u64, 0)?;
        *saved = Some(original);
    }
    Ok(())
}

pub(crate) fn disable_raw_mode() -> io::Result<()> {
    let mut saved = SAVED.lock().expect("Minik raw-mode lock poisoned");
    if let Some(original) = saved.as_ref() {
        call(abi::TTY_SET, 0, original as *const abi::Termios as u64, 0)?;
        *saved = None;
    }
    Ok(())
}

pub(crate) fn window_size() -> io::Result<crate::terminal::WindowSize> {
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
            "Minik PTY has zero geometry",
        ));
    }
    Ok(crate::terminal::WindowSize {
        columns: size.cols,
        rows: size.rows,
        width: size.xpixel,
        height: size.ypixel,
    })
}

pub(crate) fn size() -> io::Result<(u16, u16)> {
    let size = window_size()?;
    Ok((size.columns, size.rows))
}

#[cfg(feature = "events")]
fn with_raw<T>(operation: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
    let already_raw = is_raw_mode_enabled();
    if !already_raw {
        enable_raw_mode()?;
    }
    let result = operation();
    if !already_raw {
        disable_raw_mode()?;
    }
    result
}

#[cfg(feature = "events")]
pub fn position() -> io::Result<(u16, u16)> {
    use crate::event::{filter::CursorPositionFilter, poll_internal, read_internal};
    with_raw(|| {
        let mut output = io::stdout();
        output.write_all(b"\x1b[6n")?;
        output.flush()?;
        if !poll_internal(Some(Duration::from_secs(2)), &CursorPositionFilter)? {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Minik cursor response timed out",
            ));
        }
        match read_internal(&CursorPositionFilter)? {
            InternalEvent::CursorPosition(column, row) => Ok((column, row)),
            _ => Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid cursor response",
            )),
        }
    })
}

#[cfg(feature = "events")]
pub fn supports_keyboard_enhancement() -> io::Result<bool> {
    use crate::event::{
        filter::{KeyboardEnhancementFlagsFilter, PrimaryDeviceAttributesFilter},
        poll_internal, read_internal,
    };
    with_raw(|| {
        let mut output = io::stdout();
        output.write_all(b"\x1b[?u\x1b[c")?;
        output.flush()?;
        if !poll_internal(
            Some(Duration::from_secs(2)),
            &KeyboardEnhancementFlagsFilter,
        )? {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Minik keyboard response timed out",
            ));
        }
        match read_internal(&KeyboardEnhancementFlagsFilter)? {
            InternalEvent::KeyboardEnhancementFlags(_) => {
                if poll_internal(Some(Duration::ZERO), &PrimaryDeviceAttributesFilter)? {
                    read_internal(&PrimaryDeviceAttributesFilter)?;
                }
                Ok(true)
            }
            InternalEvent::PrimaryDeviceAttributes => Ok(false),
            _ => Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid keyboard response",
            )),
        }
    })
}

#[cfg(feature = "events")]
pub(crate) struct MinikEventSource {
    parser: Parser,
    geometry: (u16, u16),
    escape_since: Option<Instant>,
}

#[cfg(feature = "events")]
impl MinikEventSource {
    pub(crate) fn new() -> io::Result<Self> {
        let mut termios = abi::Termios::default();
        call(abi::TTY_GET, 0, (&raw mut termios) as u64, 0)?;
        Ok(Self {
            parser: Parser::default(),
            geometry: size()?,
            escape_since: None,
        })
    }
}

#[cfg(feature = "events")]
impl EventSource for MinikEventSource {
    fn try_read(&mut self, timeout: Option<Duration>) -> io::Result<Option<InternalEvent>> {
        let deadline = timeout.map(|duration| Instant::now() + duration);
        loop {
            if let Some(event) = self.parser.next() {
                return Ok(Some(event));
            }
            let geometry = size()?;
            if geometry != self.geometry {
                self.geometry = geometry;
                return Ok(Some(InternalEvent::Event(Event::Resize(
                    geometry.0, geometry.1,
                ))));
            }
            if self
                .escape_since
                .is_some_and(|start| start.elapsed() >= Duration::from_millis(25))
                && self.parser.buffer == [0x1b]
            {
                let event = parse_event(&self.parser.buffer, false)?;
                self.parser.buffer.clear();
                self.escape_since = None;
                return Ok(event);
            }
            let remaining = deadline.map(|end| end.saturating_duration_since(Instant::now()));
            let duration = remaining
                .unwrap_or(Duration::from_millis(25))
                .min(Duration::from_millis(25));
            let mut poll = abi::PollFd {
                fd: 0,
                events: abi::POLL_READ,
                revents: 0,
            };
            let millis = duration.as_millis().max(u128::from(!duration.is_zero()));
            let ready = call(abi::FD_POLL, (&raw mut poll) as u64, 1, millis as u64)?;
            if poll.revents & abi::POLL_INVALID != 0 {
                return Err(io::Error::from_raw_os_error(abi::BAD_FD as i32));
            }
            if ready != 0 {
                let mut input = [0u8; 1024];
                let count = call(
                    abi::FD_READ,
                    0,
                    input.as_mut_ptr() as u64,
                    input.len() as u64,
                )?;
                if count == 0 {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "Minik PTY input closed",
                    ));
                }
                if count > input.len() as u64 {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "invalid Minik PTY read count",
                    ));
                }
                self.parser.advance(&input[..count as usize], true);
                if self.parser.buffer.len() > 4096 {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "oversized terminal escape sequence",
                    ));
                }
                self.escape_since = (self.parser.buffer == [0x1b]).then(Instant::now);
                continue;
            }
            if deadline.is_some_and(|end| Instant::now() >= end) {
                return Ok(None);
            }
        }
    }
}
