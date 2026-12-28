use crate::ffi::{OsStr, OsString};
use crate::sys::pal::{checked, syscall};
use crate::{fmt, io};

pub struct Env {
    inner: crate::vec::IntoIter<(OsString, OsString)>,
}

impl fmt::Debug for Env {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.inner.as_slice()).finish()
    }
}

impl Iterator for Env {
    type Item = (OsString, OsString);
    fn next(&mut self) -> Option<Self::Item> {
        self.inner.next()
    }
}

pub fn env() -> Env {
    let vector = crate::sys::pal::text_vector::<3072>(297, 16)
        .unwrap_or_else(|error| panic!("Minik GET_ENV_EXT: {error}"));
    let pairs = vector
        .into_iter()
        .map(|entry| {
            let (key, value) = entry
                .split_once('=')
                .expect("invalid Minik environment entry");
            (OsString::from(key), OsString::from(value))
        })
        .collect::<Vec<_>>();
    Env {
        inner: pairs.into_iter(),
    }
}

pub fn getenv(key: &OsStr) -> Option<OsString> {
    env().find_map(|(name, value)| (name == key).then_some(value))
}

pub unsafe fn setenv(key: &OsStr, value: &OsStr) -> io::Result<()> {
    let (key, value) = (text(key)?, text(value)?);
    checked(unsafe {
        syscall(
            298,
            key.as_ptr() as u64,
            key.len() as u64,
            value.as_ptr() as u64,
            value.len() as u64,
        )
    })
    .map(|_| ())
}

pub unsafe fn unsetenv(key: &OsStr) -> io::Result<()> {
    let key = text(key)?;
    checked(unsafe { syscall(298, key.as_ptr() as u64, key.len() as u64, 0, 0) }).map(|_| ())
}

fn text(value: &OsStr) -> io::Result<&str> {
    value.to_str().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "Minik environment requires UTF-8",
        )
    })
}
