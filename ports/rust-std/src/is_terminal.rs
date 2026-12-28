use crate::os::fd::AsRawFd;

pub fn is_terminal<T: AsRawFd + ?Sized>(file: &T) -> bool {
    // ABI Termios is three u64 fields; consoles retain their separate native query.
    let mut termios = [0u64; 3];
    let fd = file.as_raw_fd() as u64;
    let tty = unsafe { crate::sys::syscall(275, fd, termios.as_mut_ptr() as u64, 0, 0) };
    if tty >= 0 {
        return true;
    }
    if tty != -274 {
        return false;
    }
    unsafe { crate::sys::syscall(34, fd, 0, 0, 0) == 1 }
}
