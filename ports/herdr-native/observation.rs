use super::native::{call, call4};
use minik_abi as abi;
use std::io;

fn snapshot(target: u64, mode: u64, out: &mut abi::ProcessSnapshot) -> io::Result<bool> {
    match call4(
        abi::RUNTIME_PROCESS_INFO,
        target,
        (out as *mut _) as u64,
        mode,
        0,
    )? {
        0 => return Ok(false),
        1 => {}
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid native snapshot result",
            ));
        }
    }
    out.argv.validate(abi::MAX_ARGC).map_err(|code| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid native argv: {code}"),
        )
    })?;
    out.environment.validate(abi::MAX_ENV_EXT).map_err(|code| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid native environment: {code}"),
        )
    })?;
    if out.pid == 0
        || out.birth_ms > out.observed_ms
        || out.cwd_len == 0
        || out.cwd_len > abi::MAX_PATH as u64
        || out.cwd[0] != b'/'
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid native process identity or cwd",
        ));
    }
    std::str::from_utf8(&out.cwd[..out.cwd_len as usize])
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    Ok(true)
}

pub fn snapshot_index(index: usize, out: &mut abi::ProcessSnapshot) -> io::Result<bool> {
    snapshot(index as u64, abi::PROCESS_SNAPSHOT_INDEX, out)
}

pub fn snapshot_pid(pid: u32, out: &mut abi::ProcessSnapshot) -> io::Result<()> {
    if !snapshot(u64::from(pid), abi::PROCESS_SNAPSHOT_PID, out)? {
        return Err(io::Error::from_raw_os_error(abi::NO_PROCESS as i32));
    }
    if out.pid != u64::from(pid) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "native snapshot PID differs from request",
        ));
    }
    Ok(())
}

pub fn cwd(out: &abi::ProcessSnapshot) -> io::Result<String> {
    let length = usize::try_from(out.cwd_len)
        .ok()
        .filter(|&length| length > 0 && length <= out.cwd.len() && out.cwd[0] == b'/')
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidData))?;
    std::str::from_utf8(&out.cwd[..length])
        .map(str::to_owned)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

pub fn monotonic_ms() -> io::Result<u64> {
    call(abi::MONOTONIC_MS, 0, 0, 0).map(|value| value as u64)
}

pub fn boot_id() -> io::Result<Option<String>> {
    let mut info = abi::KernelBootInfo::default();
    if call4(
        abi::RUNTIME_PROCESS_INFO,
        0,
        (&raw mut info) as u64,
        abi::PROCESS_BOOT_INFO,
        0,
    )? != 1
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid native boot identity result",
        ));
    }
    Ok(Some(
        info.id.iter().map(|byte| format!("{byte:02x}")).collect(),
    ))
}
