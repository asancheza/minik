use crate::io;
use crate::os::fd::FromRawFd;
use crate::sys::pal::{checked, syscall};

pub type Pipe = crate::sys::fd::FileDesc;

pub fn pipe() -> io::Result<(Pipe, Pipe)> {
    let mut fds = [0u64; 2];
    checked(unsafe { syscall(31, fds.as_mut_ptr() as u64, 0, 0, 0) })?;
    Ok(unsafe {
        (
            Pipe::from_raw_fd(fds[0] as i32),
            Pipe::from_raw_fd(fds[1] as i32),
        )
    })
}
