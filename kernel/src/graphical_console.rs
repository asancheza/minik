//! One bounded, gate-serialized virtual console; never consumes UART input.
use minik_abi::*;

struct Queue {
    bytes: [u8; 4096],
    start: usize,
    len: usize,
}
impl Queue {
    const EMPTY: Self = Self {
        bytes: [0; 4096],
        start: 0,
        len: 0,
    };
    fn write(&mut self, bytes: &[u8]) -> Result<usize, i64> {
        if self.len == self.bytes.len() {
            return Err(WOULD_BLOCK);
        }
        let count = bytes.len().min(self.bytes.len() - self.len);
        for &byte in &bytes[..count] {
            self.bytes[(self.start + self.len) % self.bytes.len()] = byte;
            self.len += 1;
        }
        Ok(count)
    }
    fn byte(&mut self) -> Option<u8> {
        if self.len == 0 {
            return None;
        }
        let byte = self.bytes[self.start];
        self.start = (self.start + 1) % self.bytes.len();
        self.len -= 1;
        Some(byte)
    }
    #[cfg(test)]
    fn read(&mut self, bytes: &mut [u8]) -> usize {
        let count = bytes.len().min(self.len);
        for byte in &mut bytes[..count] {
            *byte = self.byte().expect("queued byte");
        }
        count
    }
}
static mut OWNER: u64 = 0;
static mut PTY: usize = crate::pty::MAX_PTYS;
static mut BOOTSTRAP_SLAVE: bool = false;
static mut CLOSING: bool = false;
static mut CONTROLLER: u64 = 0;
static mut SELECTED: u64 = 0;
static mut INPUT: Queue = Queue::EMPTY;
static mut OUTPUT: Queue = Queue::EMPTY;
static mut COOKED: crate::console::Input = crate::console::Input::EMPTY;

pub fn owner() -> u64 {
    unsafe { OWNER }
}
pub fn context() -> (u64, u64) {
    unsafe { (CONTROLLER, SELECTED) }
}
pub fn closing() -> bool {
    unsafe { CLOSING }
}
pub fn pty() -> Result<usize, i64> {
    let index = unsafe { PTY };
    if index == crate::pty::MAX_PTYS {
        Err(NOT_TTY)
    } else {
        Ok(index)
    }
}
pub fn started() {
    unsafe {
        assert!(BOOTSTRAP_SLAVE);
        crate::pty::close(PTY, false);
        BOOTSTRAP_SLAVE = false;
    }
}
pub fn begin_close() {
    unsafe {
        CLOSING = true;
    }
}
pub fn open(pid: u64) -> Result<(), i64> {
    unsafe {
        if OWNER != 0 {
            return Err(BUSY);
        }
        let (index, _) = crate::pty::allocate(pid)?;
        PTY = index;
        BOOTSTRAP_SLAVE = true;
        OWNER = pid;
    }
    Ok(())
}
pub fn release() {
    unsafe {
        if PTY != crate::pty::MAX_PTYS {
            if BOOTSTRAP_SLAVE {
                crate::pty::close(PTY, false);
            }
            crate::pty::close(PTY, true);
        }
        PTY = crate::pty::MAX_PTYS;
        BOOTSTRAP_SLAVE = false;
        OWNER = 0;
        CLOSING = false;
        CONTROLLER = 0;
        SELECTED = 0;
        INPUT = Queue::EMPTY;
        OUTPUT = Queue::EMPTY;
        COOKED = crate::console::Input::EMPTY;
    }
}
pub fn authorize(pid: u64) -> Result<(), i64> {
    if pid != owner() || pid == 0 {
        Err(PERMISSION)
    } else {
        Ok(())
    }
}
pub fn select(controller: u64, pid: u64) {
    unsafe {
        CONTROLLER = controller;
        if SELECTED != pid {
            reset();
        }
        SELECTED = pid;
    }
}
pub fn retire(pid: u64) {
    unsafe {
        if CONTROLLER == pid {
            CONTROLLER = 0;
            SELECTED = 0;
            reset();
        } else if SELECTED == pid {
            SELECTED = CONTROLLER;
            reset();
        }
    }
}
pub fn reset() {
    unsafe {
        INPUT = Queue::EMPTY;
        COOKED = crate::console::Input::EMPTY;
    }
}
pub fn switch_raw() -> Result<(), i64> {
    unsafe {
        if COOKED.can_switch_raw() {
            Ok(())
        } else {
            Err(BUSY)
        }
    }
}
pub fn input(bytes: &[u8]) -> Result<usize, i64> {
    crate::pty::write(pty()?, true, bytes)
}
pub fn output(bytes: &mut [u8]) -> Result<usize, i64> {
    match crate::pty::read(pty()?, true, bytes) {
        Err(WOULD_BLOCK) => Ok(0),
        result => result,
    }
}
pub fn write(bytes: &[u8]) -> Result<usize, i64> {
    unsafe { OUTPUT.write(bytes) }
}
fn poll() {
    // Reserve worst-case echo space before consuming input; no dropped echo.
    unsafe {
        for _ in 0..64 {
            if OUTPUT.len > 4096 - 8 {
                break;
            }
            let queued = &mut INPUT;
            COOKED.poll_with(
                || queued.byte(),
                |bytes| {
                    OUTPUT.write(bytes).expect("reserved echo space");
                },
                1,
            );
        }
    }
}
pub fn cancel() -> bool {
    poll();
    unsafe { COOKED.take_cancelled() }
}
pub fn ready(writing: bool) -> bool {
    unsafe {
        if writing {
            return OUTPUT.len < 4096;
        }
        if crate::process::graphical_cooked() {
            poll();
            COOKED.ready()
        } else {
            COOKED.has_bytes() || INPUT.len != 0
        }
    }
}
pub fn read(bytes: &mut [u8]) -> Result<usize, i64> {
    unsafe {
        if !crate::process::console_input() {
            return Err(WOULD_BLOCK);
        }

        if crate::process::terminal_cooked() {
            poll();
            return COOKED.read(bytes);
        }

        let byte = COOKED
            .raw_byte()
            .or_else(|| INPUT.byte())
            .ok_or(WOULD_BLOCK)?;
        bytes[0] = byte;
        Ok(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queue_partial_wraparound_and_backpressure() {
        let mut q = Queue::EMPTY;
        assert_eq!(q.write(&[1; 5000]), Ok(4096));
        assert_eq!(q.write(b"x"), Err(WOULD_BLOCK));
        assert_eq!(q.read(&mut [0; 3000]), 3000);
        assert_eq!(q.write(&[2; 3000]), Ok(3000));
        let mut bytes = [0; 4096];
        assert_eq!(q.read(&mut bytes), 4096);
        assert_eq!(&bytes[..1096], &[1; 1096]);
        assert_eq!(&bytes[1096..], &[2; 3000]);
        assert_eq!(q.read(&mut bytes), 0);
    }

    #[test]
    fn owner_reset_and_isolated_transport() {
        release();
        assert_eq!(open(5), Ok(()));
        assert_eq!(open(6), Err(BUSY));
        assert_eq!(authorize(6), Err(PERMISSION));
        let index = pty().unwrap();
        assert_eq!(crate::pty::reopen(crate::pty::token(index), 5), Ok(index));
        started();
        crate::pty::set(index, Termios::RAW).unwrap();
        assert_eq!(input(b"z"), Ok(1));
        let mut bytes = [0; 1];
        assert_eq!(crate::pty::read(index, false, &mut bytes), Ok(1));
        assert_eq!(bytes[0], b'z');
        assert_eq!(crate::pty::write(index, false, b"out"), Ok(3));
        let mut bytes = [0; 8];
        assert_eq!(output(&mut bytes), Ok(3));
        assert_eq!(&bytes[..3], b"out");
        select(7, 8);
        assert_eq!(context(), (7, 8));
        input(b"stale").unwrap();
        retire(8);
        assert_eq!(context(), (7, 7));
        release();
        crate::pty::close(index, false);
        crate::pty::notifications(index);
        assert_eq!(crate::pty::token(index), 0);
        assert_eq!(open(6), Ok(()));
        let next = pty().unwrap();
        assert_eq!(
            crate::pty::read(pty().unwrap(), false, &mut bytes),
            Err(WOULD_BLOCK)
        );
        assert_eq!(output(&mut bytes), Ok(0));
        release();
        crate::pty::notifications(next);
        assert_eq!(crate::pty::token(next), 0);
    }
}
