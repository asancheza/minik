use crate::document::{Document, CAPACITY};
use core::fmt::{self, Write};
use minik_user::{
    self as os,
    buffer::Buffer,
    terminal::{Key, Keys, Screen},
};

pub mod files;
pub mod games;
pub mod server;
pub mod tools;

pub enum Error {
    Os(i64),
    Message(&'static str),
}
impl From<i64> for Error {
    fn from(value: i64) -> Self {
        Self::Os(value)
    }
}
impl From<&'static str> for Error {
    fn from(value: &'static str) -> Self {
        Self::Message(value)
    }
}
impl From<fmt::Error> for Error {
    fn from(_: fmt::Error) -> Self {
        Self::Message("output or frame capacity error")
    }
}
pub type Result<T = ()> = core::result::Result<T, Error>;

pub fn entry(name: &str, run: fn(&str) -> Result) -> i32 {
    let mut args = [0; os::MAX_ARGS];
    let result = os::args(&mut args).map_err(Error::from).and_then(|args| {
        let rest = args
            .find(char::is_whitespace)
            .map_or("", |i| args[i..].trim());
        run(rest)
    });
    match result {
        Ok(()) => 0,
        Err(Error::Os(e)) => {
            os::eprintln!("{name}: {} ({e})", os::error_message(e));
            1
        }
        Err(Error::Message(e)) => {
            os::eprintln!("{name}: {e}");
            2
        }
    }
}

pub fn console() -> Result<Screen> {
    if !os::is_console(0)? || !os::is_console(1)? {
        return Err(
            "requires console input and output; use an absolute filename, not a pipe".into(),
        );
    }
    Ok(Screen::enter())
}

pub fn next_key(keys: &mut Keys) -> Result<Key> {
    loop {
        if let Some(byte) = os::poll_key()? {
            if let Some(key) = keys.decode_key(byte) {
                return Ok(key);
            }
        } else {
            os::thread::sleep_ms(10)?;
        }
    }
}

pub fn quit(key: Key) -> bool {
    matches!(key, Key::Byte(b'q' | 3))
}

pub fn safe(out: &mut impl Write, bytes: &[u8]) -> fmt::Result {
    crate::markdown::safe(out, bytes)
}

pub fn frame(out: &Buffer<4096>) -> Result {
    os::write_all(1, out.bytes())?;
    Ok(())
}

pub fn line(out: &mut Buffer<4096>, args: fmt::Arguments<'_>) -> fmt::Result {
    out.write_fmt(args)?;
    out.write_str("\x1b[K\r\n")
}

pub struct File(pub u64);
impl File {
    pub fn close(self) -> Result {
        let fd = self.0;
        core::mem::forget(self);
        os::close(fd)?;
        Ok(())
    }
}
impl Drop for File {
    fn drop(&mut self) {
        if let Err(e) = os::close(self.0) {
            os::eprintln!("close: {} ({e})", os::error_message(e));
        }
    }
}

pub fn absolute(path: &str) -> Result {
    if !path.starts_with('/')
        || path.len() >= os::MAX_PATH
        || path.bytes().any(|b| b <= b' ' || b == 127)
    {
        return Err(
            "expected an absolute path shorter than 128 bytes, without whitespace/controls".into(),
        );
    }
    Ok(())
}

pub fn load(path: &str, document: &mut Document, create: bool) -> Result {
    absolute(path)?;
    let fd = match os::open(path, os::OPEN_READ) {
        Err(os::NOT_FOUND) if create => return Ok(()),
        value => File(value?),
    };
    let mut len = 0;
    loop {
        if len == CAPACITY {
            let mut extra = [0];
            if os::read(fd.0, &mut extra)? != 0 {
                return Err(
                    "file exceeds 8192-byte application limit; nothing loaded or saved".into(),
                );
            }
            break;
        }
        let end = (len + 4096).min(CAPACITY);
        let read = os::read(fd.0, &mut document.bytes[len..end])?;
        if read == 0 {
            break;
        }
        len += read;
    }
    document.len = len;
    Ok(())
}

pub fn save(path: &str, document: &mut Document) -> Result {
    // Permission/capacity checks precede destructive truncate, but the filesystem
    // has no rename or transactions: an I/O failure can still leave partial data.
    if document.len > os::file_limit(path)? {
        return Err("buffer exceeds backend capacity; original file unchanged".into());
    }
    let check = File(os::open(path, os::OPEN_WRITE | os::OPEN_CREATE)?);
    check.close()?;
    let fd = File(os::open(path, os::OPEN_WRITE | os::OPEN_TRUNCATE)?);
    for chunk in document.bytes[..document.len].chunks(4096) {
        os::write_all(fd.0, chunk)?;
    }
    fd.close()?;
    if path.starts_with("/data/") {
        os::storage_flush()?;
    }
    document.dirty = false;
    Ok(())
}

pub fn status_error(status: &mut Buffer<192>, result: Result) {
    status.clear();
    match result {
        Ok(()) => write!(status, "Saved").expect("short status"),
        Err(Error::Os(e)) => write!(
            status,
            "FAILED: {} ({e}); buffer retained",
            os::error_message(e)
        )
        .expect("short status"),
        Err(Error::Message(e)) => write!(status, "FAILED: {e}").expect("short status"),
    }
}

pub fn prompt(label: &str, input: &mut Buffer<160>) -> Result<bool> {
    input.clear();
    let mut keys = Keys::default();
    loop {
        let mut out = Buffer::<4096>::default();
        out.write_str("\x1b[23;1H\x1b[K")?;
        out.write_str(label)?;
        safe(&mut out, input.bytes())?;
        if input.bytes().len() == 160 {
            out.write_str(" [FULL: additional input rejected]")?;
        }
        frame(&out)?;
        match next_key(&mut keys)? {
            Key::Byte(3) => return Ok(false),
            Key::Byte(b'\r' | b'\n') => return Ok(true),
            Key::Byte(8 | 127) => {
                let mut next = Buffer::<160>::default();
                if !input.bytes().is_empty() {
                    next.write_str(&input.text()[..input.bytes().len() - 1])?;
                    *input = next;
                }
            }
            Key::Byte(b @ 0x20..=0x7e) => {
                if input.bytes().len() < 160 {
                    input.write_char(char::from(b))?;
                } else {
                    os::write_all(1, b"\x07")?;
                }
            }
            _ => {}
        }
    }
}

pub struct Output {
    buffer: Buffer<1024>,
    error: Option<i64>,
}
impl Output {
    pub fn new() -> Self {
        Self {
            buffer: Buffer::default(),
            error: None,
        }
    }
    pub fn flush(&mut self) -> Result {
        if let Some(e) = self.error {
            return Err(e.into());
        }
        os::write_all(1, self.buffer.bytes())?;
        self.buffer.clear();
        Ok(())
    }
}
impl Default for Output {
    fn default() -> Self {
        Self::new()
    }
}
impl Write for Output {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        for ch in text.chars() {
            if self.buffer.bytes().len() + ch.len_utf8() > 1024 {
                if let Err(Error::Os(e)) = self.flush() {
                    self.error = Some(e);
                    return Err(fmt::Error);
                }
            }
            self.buffer.write_char(ch)?;
        }
        Ok(())
    }
}
