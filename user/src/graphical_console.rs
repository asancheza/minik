//! Native virtual console master. All descendants are drained on close/drop.
use crate::*;
pub struct Console {
    pub pid: u64,
}
impl Console {
    pub fn open() -> Result<Self> {
        result(unsafe { raw_syscall(GRAPHICAL_CONSOLE_OPEN, 0, 0, 0, 0) })
            .map(|pid| Self { pid: pid as u64 })
    }
    pub fn input(&self, bytes: &[u8]) -> Result<usize> {
        result(unsafe {
            raw_syscall(
                GRAPHICAL_CONSOLE_INPUT,
                bytes.as_ptr() as u64,
                bytes.len() as u64,
                0,
                0,
            )
        })
    }
    pub fn output(&self, bytes: &mut [u8]) -> Result<usize> {
        result(unsafe {
            raw_syscall(
                GRAPHICAL_CONSOLE_OUTPUT,
                bytes.as_mut_ptr() as u64,
                bytes.len() as u64,
                0,
                0,
            )
        })
    }
    pub fn close(mut self) -> Result<()> {
        self.shutdown()
    }
    fn shutdown(&mut self) -> Result<()> {
        if self.pid == 0 {
            return Ok(());
        }
        result(unsafe { raw_syscall(GRAPHICAL_CONSOLE_CLOSE, 0, 0, 0, 0) })?;
        self.pid = 0;
        Ok(())
    }
}
impl Drop for Console {
    fn drop(&mut self) {
        if let Err(code) = self.shutdown() {
            eprintln!(
                "graphical console cleanup: {} ({})",
                error_message(code),
                code
            );
        }
    }
}
