use crate::{fmt, io};

pub fn errno() -> io::RawOsError {
    rtabort!("Minik syscalls return explicit errors; no implicit errno backend")
}

pub fn is_interrupted(code: io::RawOsError) -> bool {
    code == -275
}

pub fn decode_error_kind(code: io::RawOsError) -> io::ErrorKind {
    match code {
        -1 | -4 | -24 => io::ErrorKind::InvalidInput,
        -2 | -9 => io::ErrorKind::NotFound,
        -3 => io::ErrorKind::OutOfMemory,
        -5 => io::ErrorKind::NotADirectory,
        -6 => io::ErrorKind::IsADirectory,
        -7 => io::ErrorKind::AlreadyExists,
        -8 => io::ErrorKind::ReadOnlyFilesystem,
        -11 => io::ErrorKind::WouldBlock,
        -13 => io::ErrorKind::TimedOut,
        -25 | -273 => io::ErrorKind::BrokenPipe,
        -42 => io::ErrorKind::ResourceBusy,
        -84 | -141 => io::ErrorKind::StorageFull,
        -140 => io::ErrorKind::PermissionDenied,
        -144 => io::ErrorKind::DirectoryNotEmpty,
        -145 => io::ErrorKind::CrossesDevices,
        -274 => io::ErrorKind::Unsupported,
        -275 => io::ErrorKind::Interrupted,
        _ => io::ErrorKind::Uncategorized,
    }
}

pub fn format_error(code: io::RawOsError, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(f, "Minik error {code}: {:?}", decode_error_kind(code))
}
