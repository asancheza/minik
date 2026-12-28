use crate::{ArgVector, EnvVector, Result, SpawnVector, INVALID, MAX_ARGC};

pub fn argv() -> Result<ArgVector> {
    let mut vector = ArgVector::EMPTY;
    crate::result(unsafe {
        crate::raw_syscall(crate::GET_ARGV, &mut vector as *mut _ as u64, 0, 0, 0)
    })?;
    vector.validate(MAX_ARGC)?;
    Ok(vector)
}

pub fn environment() -> Result<EnvVector> {
    let mut vector = EnvVector::EMPTY;
    crate::result(unsafe {
        crate::raw_syscall(crate::GET_ENV, &mut vector as *mut _ as u64, 0, 0, 0)
    })?;
    vector.validate(crate::MAX_ENV)?;
    Ok(vector)
}

pub fn environment_extended() -> Result<crate::EnvVectorExt> {
    let mut vector = crate::EnvVectorExt::EMPTY;
    crate::result(unsafe {
        crate::raw_syscall(crate::GET_ENV_EXT, &mut vector as *mut _ as u64, 0, 0, 0)
    })?;
    vector.validate(crate::MAX_ENV_EXT)?;
    Ok(vector)
}

pub fn env_set_extended(name: &str, value: &str) -> Result<()> {
    crate::result(unsafe {
        crate::raw_syscall(
            crate::ENV_UPDATE_EXT,
            name.as_ptr() as u64,
            name.len() as u64,
            value.as_ptr() as u64,
            value.len() as u64,
        )
    })
    .map(|_| ())
}

pub fn env_unset_extended(name: &str) -> Result<()> {
    crate::result(unsafe {
        crate::raw_syscall(
            crate::ENV_UPDATE_EXT,
            name.as_ptr() as u64,
            name.len() as u64,
            0,
            0,
        )
    })
    .map(|_| ())
}

pub fn env_set(name: &str, value: &str) -> Result<()> {
    crate::result(unsafe {
        crate::raw_syscall(
            crate::ENV_SET,
            name.as_ptr() as u64,
            name.len() as u64,
            value.as_ptr() as u64,
            value.len() as u64,
        )
    })
    .map(|_| ())
}

pub fn env_unset(name: &str) -> Result<()> {
    crate::result(unsafe {
        crate::raw_syscall(
            crate::ENV_UNSET,
            name.as_ptr() as u64,
            name.len() as u64,
            0,
            0,
        )
    })
    .map(|_| ())
}

pub fn spawn_vector(
    program: &str,
    command: &str,
    argv: &ArgVector,
    stdio: Option<[u64; 3]>,
) -> Result<u64> {
    spawn_vector_call(program, command, argv, stdio, crate::SPAWN_VECTOR, 0)
}

pub fn spawn_linux(program: &str, argv: &ArgVector, stdio: Option<[u64; 3]>) -> Result<u64> {
    spawn_vector_call(program, program, argv, stdio, crate::LINUX_SPAWN, 0)
}

pub fn spawn_profile_vector(
    program: &str,
    command: &str,
    argv: &ArgVector,
    stdio: Option<[u64; 3]>,
    profile: u64,
) -> Result<u64> {
    spawn_vector_call(
        program,
        command,
        argv,
        stdio,
        crate::SPAWN_PROFILE_VECTOR,
        profile,
    )
}

fn spawn_vector_call(
    program: &str,
    command: &str,
    argv: &ArgVector,
    stdio: Option<[u64; 3]>,
    call: u64,
    profile: u64,
) -> Result<u64> {
    argv.validate(MAX_ARGC)?;
    let request = SpawnVector {
        program: program.as_ptr() as u64,
        program_len: program.len() as u64,
        command: command.as_ptr() as u64,
        command_len: command.len() as u64,
        argv: argv as *const _ as u64,
        stdio: stdio.as_ref().map_or(0, |fds| fds.as_ptr() as u64),
    };
    crate::result(unsafe { crate::raw_syscall(call, &request as *const _ as u64, profile, 0, 0) })
        .map(|pid| pid as u64)
}

/// Shell quoting affects the additive vector only, never legacy GET_ARGS.
pub fn parse(text: &str) -> Result<ArgVector> {
    if text.len() > crate::MAX_ARGS || text.as_bytes().contains(&0) {
        return Err(INVALID);
    }
    let mut vector = ArgVector::EMPTY;
    let mut token = [0; crate::MAX_ARGS];
    let (mut used, mut started, mut quote, mut escaped) = (0, false, 0, false);
    for &byte in text.as_bytes() {
        if escaped {
            token[used] = byte;
            used += 1;
            escaped = false;
        } else if byte == b'\\' && quote != b'\'' {
            escaped = true;
            started = true;
        } else if quote != 0 {
            if byte == quote {
                quote = 0;
            } else {
                token[used] = byte;
                used += 1;
            }
        } else if matches!(byte, b'\'' | b'"') {
            quote = byte;
            started = true;
        } else if byte.is_ascii_whitespace() {
            if started {
                vector.push(
                    core::str::from_utf8(&token[..used]).map_err(|_| INVALID)?,
                    MAX_ARGC,
                )?;
                used = 0;
                started = false;
            }
        } else {
            token[used] = byte;
            used += 1;
            started = true;
        }
    }
    if escaped || quote != 0 {
        return Err(INVALID);
    }
    if started {
        vector.push(
            core::str::from_utf8(&token[..used]).map_err(|_| INVALID)?,
            MAX_ARGC,
        )?;
    }
    if vector.count == 0 || vector.iter().next() == Some("") {
        return Err(INVALID);
    }
    Ok(vector)
}
