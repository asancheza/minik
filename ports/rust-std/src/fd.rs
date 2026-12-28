use crate::io::{self, BorrowedCursor, IoSlice, IoSliceMut};
use crate::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, IntoRawFd, OwnedFd, RawFd};
use crate::sys::pal::{checked, syscall};
use crate::sys::{AsInner, FromInner, IntoInner};

#[derive(Debug)]
pub struct FileDesc(OwnedFd);

impl FileDesc {
    pub fn read(&self, buf: &mut [u8]) -> io::Result<usize> {
        let count = checked(unsafe {
            syscall(
                27,
                self.as_raw_fd() as u64,
                buf.as_mut_ptr() as u64,
                buf.len() as u64,
                0,
            )
        })?;
        if count > buf.len() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Minik read exceeds buffer",
            ));
        }
        Ok(count)
    }

    pub fn read_buf(&self, mut cursor: BorrowedCursor<'_, u8>) -> io::Result<()> {
        let count = self.read(cursor.ensure_init())?;
        // ensure_init initialized the entire writable region, and read checked count.
        unsafe { cursor.advance(count) };
        Ok(())
    }

    pub fn read_vectored(&self, bufs: &mut [IoSliceMut<'_>]) -> io::Result<usize> {
        io::default_read_vectored(|buf| self.read(buf), bufs)
    }

    pub fn is_read_vectored(&self) -> bool {
        false
    }

    pub fn read_to_end(&self, bytes: &mut Vec<u8>) -> io::Result<usize> {
        let start = bytes.len();
        let mut buf = [0; 1024];
        loop {
            match self.read(&mut buf) {
                Ok(0) => return Ok(bytes.len() - start),
                Ok(n) => bytes.extend_from_slice(&buf[..n]),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
    }

    pub fn write(&self, buf: &[u8]) -> io::Result<usize> {
        let count = checked(unsafe {
            syscall(
                28,
                self.as_raw_fd() as u64,
                buf.as_ptr() as u64,
                buf.len() as u64,
                0,
            )
        })?;
        if count > buf.len() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Minik write exceeds buffer",
            ));
        }
        Ok(count)
    }

    pub fn write_vectored(&self, bufs: &[IoSlice<'_>]) -> io::Result<usize> {
        io::default_write_vectored(|buf| self.write(buf), bufs)
    }

    pub fn is_write_vectored(&self) -> bool {
        false
    }

    pub fn duplicate(&self) -> io::Result<Self> {
        self.0.try_clone().map(Self)
    }
    pub fn try_clone(&self) -> io::Result<Self> {
        self.duplicate()
    }

    pub fn set_nonblocking(&self, enabled: bool) -> io::Result<()> {
        checked(unsafe { syscall(280, self.as_raw_fd() as u64, u64::from(enabled), 1, 0) })
            .map(|_| ())
    }
}

impl AsRawFd for FileDesc {
    fn as_raw_fd(&self) -> RawFd {
        self.0.as_raw_fd()
    }
}
impl AsFd for FileDesc {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}
impl FromRawFd for FileDesc {
    unsafe fn from_raw_fd(fd: RawFd) -> Self {
        Self(unsafe { OwnedFd::from_raw_fd(fd) })
    }
}
impl IntoRawFd for FileDesc {
    fn into_raw_fd(self) -> RawFd {
        self.0.into_raw_fd()
    }
}
impl FromInner<OwnedFd> for FileDesc {
    fn from_inner(fd: OwnedFd) -> Self {
        Self(fd)
    }
}
impl IntoInner<OwnedFd> for FileDesc {
    fn into_inner(self) -> OwnedFd {
        self.0
    }
}
impl AsInner<OwnedFd> for FileDesc {
    fn as_inner(&self) -> &OwnedFd {
        &self.0
    }
}
