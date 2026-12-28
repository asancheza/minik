use minik_abi::{
    ArgVector, EnvVectorExt, Identity, BAD_FD, BROKEN_PIPE, FD_CLOSE, FD_READ, FD_WRITE, INVALID,
    MAX_ARGC, MAX_ENV_EXT, NO_MEMORY, PERMISSION, QUOTA, READ_ONLY, TOO_LARGE, WOULD_BLOCK,
};

pub const ENOSYS: i64 = -38;
pub const STACK_BYTES: usize = 4096;

pub struct Image {
    pub entry: u64,
    pub phdr: u64,
    pub phnum: u64,
}

fn text(
    bytes: &mut [u8; STACK_BYTES],
    cursor: &mut usize,
    top: u64,
    value: &[u8],
) -> Result<u64, i64> {
    *cursor = cursor.checked_sub(value.len() + 1).ok_or(TOO_LARGE)?;
    bytes[*cursor..*cursor + value.len()].copy_from_slice(value);
    Ok(top - STACK_BYTES as u64 + *cursor as u64)
}

pub fn stack(
    image: &Image,
    argv: &ArgVector,
    environment: &EnvVectorExt,
    identity: Identity,
    executable: &str,
    top: u64,
    bytes: &mut [u8; STACK_BYTES],
) -> Result<u64, i64> {
    argv.validate(MAX_ARGC)?;
    environment.validate(MAX_ENV_EXT)?;
    let mut random = [0; 16];
    crate::security::random(&mut random)?;
    bytes.fill(0);
    let mut cursor = STACK_BYTES - random.len();
    bytes[cursor..].copy_from_slice(&random);
    let random_address = top - random.len() as u64;
    let execfn = text(bytes, &mut cursor, top, executable.as_bytes())?;
    let mut words = [0u64; 1 + MAX_ARGC + 1 + MAX_ENV_EXT + 1 + 16 * 2];
    let mut used = 0;
    words[used] = argv.count;
    used += 1;
    for arg in argv.iter() {
        words[used] = text(bytes, &mut cursor, top, arg.as_bytes())?;
        used += 1;
    }
    used += 1;
    for entry in environment.iter() {
        words[used] = text(bytes, &mut cursor, top, entry.as_bytes())?;
        used += 1;
    }
    used += 1;
    for (key, value) in [
        (3, image.phdr),
        (4, 56),
        (5, image.phnum),
        (6, 4096),
        (7, 0),
        (8, 0),
        (9, image.entry),
        (11, u64::from(identity.uid)),
        (12, u64::from(identity.uid)),
        (13, u64::from(identity.gid)),
        (14, u64::from(identity.gid)),
        (17, 100),
        (23, 0),
        (25, random_address),
        (31, execfn),
        (0, 0),
    ] {
        words[used] = key;
        words[used + 1] = value;
        used += 2;
    }
    let start = cursor.checked_sub(used * 8).ok_or(TOO_LARGE)? & !15;
    for (index, word) in words[..used].iter().enumerate() {
        bytes[start + index * 8..start + index * 8 + 8].copy_from_slice(&word.to_le_bytes());
    }
    Ok(top - STACK_BYTES as u64 + start as u64)
}

pub fn native(number: u64) -> Option<u64> {
    match number {
        0 => Some(FD_READ),
        1 => Some(FD_WRITE),
        3 => Some(FD_CLOSE),
        _ => None,
    }
}

pub fn number(native: u64) -> u64 {
    match native {
        FD_READ => 0,
        FD_WRITE => 1,
        FD_CLOSE => 3,
        _ => unreachable!("unsupported Linux syscall retry"),
    }
}

pub fn native_frame(mut frame: crate::arch::Frame) -> crate::arch::Frame {
    frame.rdi &= u32::MAX as u64;
    if frame.rax == FD_CLOSE {
        frame.rsi = 0;
        frame.rdx = 0;
    }
    frame.r10 = 0;
    frame
}

pub fn result(value: i64) -> i64 {
    if value >= 0 {
        return value;
    }
    -match value {
        BAD_FD => 9,
        BROKEN_PIPE => 32,
        INVALID => 14,
        PERMISSION => 13,
        READ_ONLY => 30,
        NO_MEMORY | QUOTA => 12,
        TOO_LARGE => 22,
        WOULD_BLOCK => 11,
        _ => 5,
    }
}

pub fn uname() -> [u8; 65 * 6] {
    let mut bytes = [0; 65 * 6];
    for (index, value) in [
        "MiniK",
        "minik",
        "0.1-linux-abi",
        "experimental",
        "x86_64",
        "(none)",
    ]
    .iter()
    .enumerate()
    {
        bytes[index * 65..index * 65 + value.len()].copy_from_slice(value.as_bytes());
    }
    bytes
}
