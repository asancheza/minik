use crate::sys::pal::syscall;

pub fn fill_bytes(bytes: &mut [u8]) {
    for chunk in bytes.chunks_mut(256) {
        let result = unsafe { syscall(65, chunk.as_mut_ptr() as u64, chunk.len() as u64, 0, 0) };
        rtassert!(result == chunk.len() as i64);
    }
}
