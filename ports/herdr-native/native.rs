use minik_abi as abi;
use std::io;

pub(super) fn call(number: u64, a: u64, b: u64, c: u64) -> io::Result<usize> {
    call4(number, a, b, c, 0)
}

pub(super) fn call4(number: u64, a: u64, b: u64, c: u64, d: u64) -> io::Result<usize> {
    let result: i64;
    unsafe {
        core::arch::asm!(
            "int 0x80",
            inlateout("rax") number => result,
            in("rdi") a, in("rsi") b, in("rdx") c, in("r10") d,
            options(nostack),
        );
    }
    if result < 0 {
        Err(io::Error::from_raw_os_error(result as i32))
    } else {
        Ok(result as usize)
    }
}

pub(super) fn check_local_peer(fd: u64) -> io::Result<()> {
    let mut peer = abi::LocalPeer::default();
    let mut identity = abi::Identity::default();
    call(abi::LOCAL_PEER, fd, (&raw mut peer) as u64, 0)?;
    call(abi::IDENTITY, (&raw mut identity) as u64, 0, 0)?;
    if peer.uid != identity.uid {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "native Herdr local peer belongs to a different user",
        ));
    }
    Ok(())
}

pub(super) struct Fd(pub(super) u64);

impl Drop for Fd {
    fn drop(&mut self) {
        if let Err(error) = call(abi::FD_CLOSE, self.0, 0, 0) {
            eprintln!("native Herdr descriptor close failed: {error}");
            std::process::abort();
        }
    }
}
