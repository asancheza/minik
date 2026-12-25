use super::{Error, Player, INPUT_LIMIT};
use minik_user::{self as os, http};

#[derive(Debug)]
pub enum LoadError {
    Media(Error),
    Http(http::Error),
    System(i64),
    Authorization,
}
pub enum Source<'a> {
    /// Only construct after a trusted local UI file-open decision, never remote HTML.
    TrustedFile(&'a str),
    Https(&'a str),
}
struct Input(u64);
impl Drop for Input {
    fn drop(&mut self) {
        if let Err(error) = os::memory::unmap(self.0, INPUT_LIMIT / 4096) {
            os::eprintln!("media input unmap: {} ({error})", os::error_message(error));
        }
    }
}
/// Blocking bounded load. The caller must use its network owner, not a WM render tick.
pub fn open(source: Source<'_>) -> Result<Player, LoadError> {
    let input = Input(
        os::memory::reserve(INPUT_LIMIT / 4096, os::VM_READ | os::VM_WRITE)
            .map_err(LoadError::System)?,
    );
    let bytes = unsafe { core::slice::from_raw_parts_mut(input.0 as *mut u8, INPUT_LIMIT) };
    let length = match source {
        Source::TrustedFile(path) => {
            if !path.starts_with('/')
                || path.len() >= os::MAX_PATH
                || path.bytes().any(|b| b < 32 || b == 127)
            {
                return Err(LoadError::Authorization);
            }
            let fd = os::open(path, os::OPEN_READ).map_err(LoadError::System)?;
            let read = (|| {
                let mut used: usize = 0;
                while used < bytes.len() {
                    let n = os::read(fd, &mut bytes[used..])?;
                    if n == 0 {
                        return Ok(used);
                    }
                    used += n;
                }
                let mut extra = [0];
                if os::read(fd, &mut extra)? != 0 {
                    return Err(os::NO_MEMORY);
                }
                Ok(used)
            })();
            let closed = os::close(fd);
            let length = read.map_err(LoadError::System)?;
            closed.map_err(LoadError::System)?;
            length
        }
        Source::Https(url) => {
            if !url.starts_with("https://") {
                return Err(LoadError::Authorization);
            }
            http::Url::parse(url).map_err(LoadError::Http)?;
            let mut used: usize = 0;
            http::stream_get(url, INPUT_LIMIT, |chunk| {
                let end = used.checked_add(chunk.len()).ok_or(http::Error::Limit)?;
                bytes
                    .get_mut(used..end)
                    .ok_or(http::Error::Limit)?
                    .copy_from_slice(chunk);
                used = end;
                Ok(())
            })
            .map_err(LoadError::Http)?
        }
    };
    Player::open_bytes(&bytes[..length]).map_err(LoadError::Media)
}
