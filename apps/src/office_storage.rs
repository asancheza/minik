//! Staged Minik VFS writes. Never truncate the destination.
#[cfg(target_os = "none")]
use minik_user as os;

pub fn fingerprint(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
    })
}

#[cfg(target_os = "none")]
pub fn read(path: &str, bytes: &mut [u8]) -> os::Result<usize> {
    let fd = os::open(path, os::OPEN_READ)?;
    let result = (|| {
        let stat = os::control::fstat(fd)?;
        if stat.kind != 0 {
            return Err(os::INVALID);
        }
        let mut used = 0;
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
    match result {
        Ok(n) => closed.map(|_| n),
        Err(e) => {
            if let Err(close) = closed {
                os::eprintln!("office: read close failed {}", close);
            }
            Err(e)
        }
    }
}

#[cfg(target_os = "none")]
#[derive(Debug)]
pub struct SaveError {
    pub code: i64,
    pub committed: bool,
}
#[cfg(target_os = "none")]
impl From<i64> for SaveError {
    fn from(code: i64) -> Self {
        Self {
            code,
            committed: false,
        }
    }
}
#[cfg(target_os = "none")]
pub fn save(
    path: &str,
    bytes: &[u8],
    expected: &mut Option<u64>,
    scratch: &mut [u8],
    nonce: u32,
) -> Result<(), SaveError> {
    use crate::desktop::Text;
    use core::fmt::Write;
    let metadata = if let Some(hash) = *expected {
        let n = read(path, scratch)?;
        if fingerprint(&scratch[..n]) != hash {
            return Err(os::BUSY.into());
        }
        // Check write permission without destroying any bytes.
        let fd = os::open(path, os::OPEN_WRITE)?;
        let metadata = os::control::fstat(fd);
        let closed = os::close(fd);
        let metadata = match metadata {
            Ok(value) => {
                closed?;
                value
            }
            Err(error) => {
                if let Err(close) = closed {
                    os::eprintln!("office: permission check close failed {}", close);
                }
                return Err(error.into());
            }
        };
        Some(metadata)
    } else {
        None
    };
    let parent = path.rsplit_once('/').ok_or(os::INVALID)?.0;
    let mut temporary = Text::<127>::default();
    write!(
        temporary,
        "{}/office-{}-{}.pending",
        parent,
        os::monotonic_ms()?,
        nonce
    )
    .map_err(|_| os::TOO_LARGE)?;
    os::create(temporary.as_str(), false)?;
    let mut committed = false;
    let result: os::Result<()> = (|| {
        if let Some(metadata) = metadata {
            let stage = os::control::stat(temporary.as_str())?;
            if stage.uid != metadata.uid || stage.gid != metadata.gid {
                os::control::chown(
                    temporary.as_str(),
                    u64::from(metadata.uid),
                    u64::from(metadata.gid),
                )?;
            }
            if stage.mode != metadata.mode {
                os::control::chmod(temporary.as_str(), metadata.mode)?;
            }
        }
        let fd = os::open(temporary.as_str(), os::OPEN_WRITE)?;
        let written = os::write_all(fd, bytes);
        let closed = os::close(fd);
        if let Err(e) = written {
            if let Err(close) = closed {
                os::eprintln!("office: stage close failed {}", close);
            }
            return Err(e);
        }
        closed?;
        os::storage_flush()?;
        if expected.is_some() {
            os::rename(temporary.as_str(), path)?;
        } else {
            os::rename_no_replace(temporary.as_str(), path)?;
        }
        // A failed final flush is reported; remember the committed identity for retry.
        *expected = Some(fingerprint(bytes));
        committed = true;
        os::storage_flush()
    })();
    if let Err(e) = result {
        match os::unlink(temporary.as_str()) {
            Ok(()) | Err(os::NOT_FOUND) => (),
            Err(cleanup) => os::eprintln!("office: stage cleanup failed {}", cleanup),
        }
        return Err(SaveError { code: e, committed });
    }
    Ok(())
}
