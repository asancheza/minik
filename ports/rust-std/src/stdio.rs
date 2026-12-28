use crate::io::{self, IoSlice};
use crate::sys::pal::{checked, syscall};

pub struct Stdin;
pub struct Stdout;
pub struct Stderr;

impl Stdin {
    pub const fn new() -> Self {
        Self
    }
}

impl io::Read for Stdin {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        checked(unsafe { syscall(27, 0, buf.as_mut_ptr() as u64, buf.len() as u64, 0) })
    }
}

macro_rules! output {
    ($type:ident, $fd:literal) => {
        impl $type {
            pub const fn new() -> Self {
                Self
            }
        }
        impl io::Write for $type {
            fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                checked(unsafe { syscall(28, $fd, buf.as_ptr() as u64, buf.len() as u64, 0) })
            }
            fn write_vectored(&mut self, bufs: &[IoSlice<'_>]) -> io::Result<usize> {
                self.write(
                    bufs.iter()
                        .find(|buf| !buf.is_empty())
                        .map_or(&[], |buf| &**buf),
                )
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
    };
}
output!(Stdout, 1);
output!(Stderr, 2);

pub const STDIN_BUF_SIZE: usize = 1024;

pub fn is_ebadf(error: &io::Error) -> bool {
    error.raw_os_error() == Some(-24)
}

pub fn panic_output() -> Option<Stderr> {
    Some(Stderr)
}
