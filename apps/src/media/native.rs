use super::{
    hls::{self, Address, Download, Transport},
    Error, Player, INPUT_LIMIT,
};
use core::fmt::Write;
use minik_user::{self as os, http};

#[derive(Debug)]
pub enum LoadError {
    Media(Error),
    Http(http::Error),
    System(i64),
    Authorization,
}
impl core::fmt::Display for LoadError {
    fn fmt(&self, out: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Media(error) => write!(out, "media {error:?}"),
            Self::Http(error) => write!(out, "{error}"),
            Self::System(error) => write!(out, "{} ({error})", os::error_message(*error)),
            Self::Authorization => {
                out.write_str("source requires HTTPS or a trusted local file-open decision")
            }
        }
    }
}
pub enum Source<'a> {
    /// Only construct after a trusted local UI file-open decision, never remote HTML.
    TrustedFile(&'a str),
    Https(&'a str),
}
struct Input(u64, usize);
impl Drop for Input {
    fn drop(&mut self) {
        if let Err(error) = os::memory::unmap(self.0, self.1) {
            os::eprintln!("media input unmap: {} ({error})", os::error_message(error));
        }
    }
}
pub struct Loaded {
    memory: Input,
    length: usize,
}
impl Loaded {
    pub fn bytes(&self) -> &[u8] {
        unsafe { core::slice::from_raw_parts(self.memory.0 as *const u8, self.length) }
    }
}
/// Blocking bounded load. The caller must use its network owner, not a WM render tick.
pub fn load(source: Source<'_>) -> Result<Loaded, LoadError> {
    let input = Input(
        os::memory::reserve(INPUT_LIMIT / 4096, os::VM_READ | os::VM_WRITE)
            .map_err(LoadError::System)?,
        INPUT_LIMIT / 4096,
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
                    return Err(os::TOO_LARGE);
                }
                Ok(used)
            })();
            let closed = os::close(fd);
            let length = read.map_err(LoadError::System)?;
            closed.map_err(LoadError::System)?;
            length
        }
        Source::Https(url) => {
            if !url
                .get(..8)
                .is_some_and(|s| s.eq_ignore_ascii_case("https://"))
            {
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
    Ok(Loaded {
        memory: input,
        length,
    })
}
/// Legacy MPEG entry point; all source I/O is shared with the async session.
pub fn open(source: Source<'_>) -> Result<Player, LoadError> {
    let input = load(source)?;
    let mut player = Player::open_bytes(input.bytes()).map_err(LoadError::Media)?;
    drop(input);
    if let Err(error) = player.enable_audio() {
        os::eprintln!("media audio unavailable: {error:?}; video-only playback");
    }
    Ok(player)
}

pub struct HttpTransport;
impl Transport for HttpTransport {
    fn resolve(&mut self, base: &str, reference: &str, output: &mut Address) -> Result<(), Error> {
        hls::uri(reference)?;
        let url = http::Url::parse(base)
            .and_then(|u| u.resolve(reference))
            .map_err(|error| {
                os::eprintln!("media URL: {error}");
                Error::Network
            })?;
        let mut text = os::buffer::Buffer::<1100>::default();
        write!(text, "{url}").map_err(|_| Error::Limit)?;
        output.set(text.text())
    }
    fn fetch(&mut self, url: &str, output: &mut [u8]) -> Result<Download, Error> {
        if !url.starts_with("https://") {
            return Err(Error::Format);
        }
        let before = os::monotonic_ms().map_err(Error::System)?;
        let mut used: usize = 0;
        let (bytes, final_url) = http::stream_get_resolved(url, output.len(), |chunk| {
            let end = used.checked_add(chunk.len()).ok_or(http::Error::Limit)?;
            output
                .get_mut(used..end)
                .ok_or(http::Error::Limit)?
                .copy_from_slice(chunk);
            used = end;
            Ok(())
        })
        .map_err(|error| {
            os::eprintln!("media HTTPS: {error}");
            Error::Network
        })?;
        let elapsed_ms = os::monotonic_ms()
            .map_err(Error::System)?
            .checked_sub(before)
            .ok_or(Error::Clock)?
            .max(1);
        let mut text = os::buffer::Buffer::<1100>::default();
        write!(text, "{final_url}").map_err(|_| Error::Limit)?;
        let mut final_url = Address::default();
        final_url.set(text.text())?;
        Ok(Download {
            bytes,
            elapsed_ms,
            final_url: Some(final_url),
        })
    }
}

/// A single sequential network owner; no concurrent TLS or worker lifetime.
/// Keeps only master text and bounded fetch scratch, not decoded frame queues.
pub struct Hls {
    memory: Input,
    master_length: usize,
    master_url: Address,
    adaptive: hls::Adaptive,
    transport: HttpTransport,
}
impl Hls {
    pub fn open(url: &str) -> Result<Self, Error> {
        let mut master_url = Address::default();
        master_url.set(url)?;
        let pages = (INPUT_LIMIT + 2 * hls::PLAYLIST_LIMIT) / 4096;
        let memory = Input(
            os::memory::reserve(pages, os::VM_READ | os::VM_WRITE).map_err(Error::System)?,
            pages,
        );
        let master_bytes =
            unsafe { core::slice::from_raw_parts_mut(memory.0 as *mut u8, hls::PLAYLIST_LIMIT) };
        let mut transport = HttpTransport;
        let downloaded = transport.fetch(url, master_bytes)?;
        if let Some(url) = downloaded.final_url {
            master_url = url;
        }
        let text =
            core::str::from_utf8(&master_bytes[..downloaded.bytes]).map_err(|_| Error::Format)?;
        let master = hls::Master::parse(text)?;
        let adaptive = hls::Adaptive::new(&master);
        Ok(Self {
            memory,
            master_length: downloaded.bytes,
            master_url,
            adaptive,
            transport,
        })
    }
    pub fn next(&mut self, buffer_ms: u64) -> Result<Option<Player>, Error> {
        let master_bytes =
            unsafe { core::slice::from_raw_parts(self.memory.0 as *const u8, self.master_length) };
        let text = core::str::from_utf8(master_bytes).map_err(|_| Error::Format)?;
        let master = hls::Master::parse(text)?;
        let playlist = unsafe {
            core::slice::from_raw_parts_mut(
                (self.memory.0 as *mut u8).add(hls::PLAYLIST_LIMIT),
                hls::PLAYLIST_LIMIT,
            )
        };
        let segment = unsafe {
            core::slice::from_raw_parts_mut(
                (self.memory.0 as *mut u8).add(2 * hls::PLAYLIST_LIMIT),
                INPUT_LIMIT,
            )
        };
        self.adaptive.next_segment(
            &master,
            self.master_url.text(),
            &mut self.transport,
            playlist,
            segment,
            buffer_ms,
        )
    }
    pub fn last_duration_ms(&self) -> u64 {
        self.adaptive.last_duration_ms()
    }
    pub fn stats(&self) -> hls::AdaptiveStats {
        self.adaptive.stats()
    }
}
