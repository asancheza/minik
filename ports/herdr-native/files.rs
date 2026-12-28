use super::native;
use minik_abi as abi;
use std::fs::{File, TryLockError};
use std::io;
use std::os::fd::{AsRawFd, FromRawFd};
use std::path::{Path, PathBuf};
use sha2::{Digest, Sha256};

pub(crate) fn identity_file(path: &Path) -> io::Result<Option<String>> {
    use std::io::Read;
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut bytes = Vec::new();
    file.take(4097).read_to_end(&mut bytes)?;
    if bytes.len() > 4096 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "native identity file exceeds 4096 bytes"));
    }
    let value = String::from_utf8(bytes).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let value = value.trim();
    if value.chars().any(char::is_control) {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "native identity file contains control characters"));
    }
    Ok((!value.is_empty()).then(|| value.to_owned()))
}

pub fn machine_id() -> Option<String> {
    match identity_file(Path::new("/etc/machine-id")) {
        Ok(value) => value.filter(|value| value != "uninitialized"),
        Err(error) => {
            eprintln!("native machine identity unavailable: {error}");
            None
        }
    }
}

pub fn hostname() -> String {
    match identity_file(Path::new("/etc/hostname")) {
        Ok(Some(value)) => value,
        Ok(None) => {
            eprintln!("native hostname unavailable: /etc/hostname is not configured");
            String::new()
        }
        Err(error) => {
            eprintln!("native hostname unavailable: {error}");
            String::new()
        }
    }
}

pub fn sha256_file(path: &Path) -> io::Result<String> {
    use std::io::Read;
    let mut file = File::open(path)?;
    let mut digest = Sha256::new();
    let mut buffer = [0u8; 4096];
    loop {
        let size = file.read(&mut buffer)?;
        if size == 0 { break; }
        digest.update(&buffer[..size]);
    }
    Ok(digest.finalize().iter().map(|byte| format!("{byte:02x}")).collect())
}

fn text(path: &Path) -> io::Result<&str> {
    let text = path
        .to_str()
        .filter(|text| !text.is_empty() && !text.as_bytes().contains(&0))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid native Herdr path"))?;
    Ok(text)
}

fn open(path: &Path, flags: u64, mode: u64) -> io::Result<File> {
    let path = text(path)?;
    let fd = native::call4(
        abi::FD_OPEN,
        path.as_ptr() as u64,
        path.len() as u64,
        flags,
        mode,
    )?;
    Ok(unsafe { File::from_raw_fd(fd as i32) })
}

fn private_directory(path: &Path) -> io::Result<File> {
    let flags = abi::OPEN_READ
        | abi::OPEN_CREATE
        | abi::OPEN_EXCLUSIVE
        | abi::OPEN_MODE
        | abi::OPEN_DIRECTORY;
    match open(path, flags, 0o700) {
        Ok(file) => Ok(file),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            open(path, abi::OPEN_READ | abi::OPEN_DIRECTORY, 0)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let parent = path
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty());
            let parent = parent.ok_or(error)?;
            drop(private_directory(parent)?);
            open(path, flags, 0o700).or_else(|error| {
                if error.kind() == io::ErrorKind::AlreadyExists {
                    open(path, abi::OPEN_READ | abi::OPEN_DIRECTORY, 0)
                } else {
                    Err(error)
                }
            })
        }
        Err(error) => Err(error),
    }
}

pub fn private_dir(path: &Path) -> io::Result<()> {
    private_directory(path).map(drop)
}

pub fn sync_directory(path: &Path) -> io::Result<()> {
    let _directory = open(path, abi::OPEN_READ | abi::OPEN_DIRECTORY, 0)?;
    // Frozen FD_SYNC rejects directories. Use the real, permission-checked device flush.
    native::call(abi::STORAGE_FLUSH, 0, 0, 0).map(|_| ())
}

pub fn tighten_private_dir(path: &Path) -> io::Result<()> {
    let directory = private_directory(path)?;
    native::call(abi::FD_CHMOD, directory.as_raw_fd() as u64, 0o700, 0).map(|_| ())
}

pub fn private_file(path: &Path) -> io::Result<File> {
    open(
        path,
        abi::OPEN_WRITE | abi::OPEN_CREATE | abi::OPEN_EXCLUSIVE | abi::OPEN_MODE,
        0o600,
    )
}

pub fn user_id() -> io::Result<u32> {
    let mut identity = abi::Identity::default();
    native::call(abi::IDENTITY, (&raw mut identity) as u64, 0, 0)?;
    Ok(identity.uid)
}

fn file_stat(file: &File) -> io::Result<abi::FileStat> {
    let mut stat = abi::FileStat::default();
    native::call(abi::FSTAT, file.as_raw_fd() as u64, (&raw mut stat) as u64, 0)?;
    Ok(stat)
}

pub fn secure_state_dir(path: &Path) -> io::Result<()> {
    let directory = open(path, abi::OPEN_READ | abi::OPEN_DIRECTORY, 0)?;
    let stat = file_stat(&directory)?;
    if stat.kind != 1 || stat.uid != user_id()? || stat.mode & 0o077 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "native state directory must belong to this user and be private",
        ));
    }
    Ok(())
}

pub fn private_launch_file(file: &File, path: &Path) -> io::Result<bool> {
    let stat = file_stat(file)?;
    let uid = user_id()?;
    if stat.kind != 0 || stat.uid != uid || stat.mode & 0o077 != 0 {
        return Ok(false);
    }
    let path = text(path)?;
    let mut named = abi::FileStat::default();
    native::call(abi::STAT, path.as_ptr() as u64, path.len() as u64, (&raw mut named) as u64)?;
    Ok(named.node == stat.node && named.kind == 0 && named.uid == uid && named.mode & 0o077 == 0)
}

pub fn open_state_temp(path: &Path) -> io::Result<File> {
    let file = match open(path, abi::OPEN_WRITE, 0) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return private_file(path),
        Err(error) => return Err(error),
    };
    let mut stat = abi::FileStat::default();
    let mut identity = abi::Identity::default();
    native::call(
        abi::FSTAT,
        file.as_raw_fd() as u64,
        (&raw mut stat) as u64,
        0,
    )?;
    native::call(abi::IDENTITY, (&raw mut identity) as u64, 0, 0)?;
    if stat.kind != 0 || stat.uid != identity.uid {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "refusing a foreign or non-file native state temporary",
        ));
    }
    native::call(abi::FD_CHMOD, file.as_raw_fd() as u64, 0o600, 0)?;
    file.set_len(0)?;
    Ok(file)
}

pub fn open_secret_temp(path: &Path) -> io::Result<File> {
    open_state_temp(path)
}

pub fn rename_noreplace(from: &Path, to: &Path) -> io::Result<()> {
    let (from, to) = (text(from)?, text(to)?);
    native::call4(
        abi::RENAME_NO_REPLACE,
        from.as_ptr() as u64,
        from.len() as u64,
        to.as_ptr() as u64,
        to.len() as u64,
    )
    .map(|_| ())
}

pub fn is_link(metadata: &std::fs::Metadata) -> bool {
    metadata.file_type().is_symlink()
}

pub fn try_lock(file: &File) -> bool {
    match file.try_lock() {
        Ok(()) => true,
        Err(TryLockError::WouldBlock) => false,
        Err(TryLockError::Error(error)) => {
            eprintln!("native Herdr file lock failed: {error}");
            false
        }
    }
}

pub fn data_dirs() -> (PathBuf, PathBuf) {
    let home = std::env::home_dir().unwrap_or_else(|| "/".into());
    (home.join(".local/state"), home.join(".config"))
}
