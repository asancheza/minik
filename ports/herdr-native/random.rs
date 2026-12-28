use super::native;
use std::io;

pub fn try_random_bytes(bytes: &mut [u8]) -> io::Result<()> {
    for chunk in bytes.chunks_mut(256) {
        let count = native::call(
            minik_abi::RANDOM_BYTES,
            chunk.as_mut_ptr() as u64,
            chunk.len() as u64,
            0,
        )?;
        if count != chunk.len() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Minik hardware randomness returned a short fill",
            ));
        }
    }
    Ok(())
}

pub fn random_bytes(bytes: &mut [u8]) {
    try_random_bytes(bytes).expect("Minik hardware randomness available");
}

#[unsafe(no_mangle)]
unsafe fn __getrandom_v03_custom(dest: *mut u8, len: usize) -> Result<(), getrandom::Error> {
    if len == 0 {
        return Ok(());
    }
    // The writable destination may be uninitialized; initialize it before forming a u8 slice.
    unsafe { dest.write_bytes(0, len) };
    let bytes = unsafe { std::slice::from_raw_parts_mut(dest, len) };
    try_random_bytes(bytes).map_err(|error| {
        eprintln!("native Herdr hardware randomness failed: {error}");
        error
            .raw_os_error()
            .and_then(i32::checked_abs)
            .and_then(|code| u16::try_from(code).ok())
            .map_or(getrandom::Error::UNEXPECTED, getrandom::Error::new_custom)
    })
}
