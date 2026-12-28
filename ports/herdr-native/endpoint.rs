use super::files;
use super::native::call;
use minik_abi as abi;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_MARKER: AtomicU64 = AtomicU64::new(0);

pub fn endpoints(state: &Path) -> io::Result<(PathBuf, String)> {
    let run = match std::env::var_os("XDG_RUNTIME_DIR").filter(|value| !value.is_empty()) {
        Some(path) => Some(PathBuf::from(path)),
        None => {
            let mut caller = abi::Identity::default();
            call(abi::IDENTITY, (&raw mut caller) as u64, 0, 0)?;
            let path = PathBuf::from(format!("/run/user/{}", caller.uid));
            match fs::metadata(&path) {
                Ok(metadata) => metadata.is_dir().then_some(path),
                Err(error) if error.kind() == io::ErrorKind::NotFound => None,
                Err(error) => return Err(error),
            }
        }
    };
    Ok((
        run.map_or_else(|| state.to_path_buf(), |run| run.join("herdr-core")),
        String::new(),
    ))
}

pub fn check_socket(path: &Path, generation_hex: usize) -> io::Result<()> {
    path.to_str()
        .filter(|text| {
            !text.is_empty() && !text.as_bytes().contains(&0) && text.len() <= abi::MAX_PATH
        })
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid native socket path"))?;
    let holder = path.with_extension("holder.sock");
    let leaf = holder
        .file_name()
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    let extra = generation_hex
        .checked_add(1)
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    if leaf.len().checked_add(extra).is_none_or(|size| size > 47)
        || holder
            .as_os_str()
            .len()
            .checked_add(extra)
            .is_none_or(|size| size > abi::MAX_PATH)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "holder path exceeds native 47-byte filename or 128-byte endpoint limits",
        ));
    }
    Ok(())
}

fn identity(file: &File) -> io::Result<abi::FileStat> {
    let mut stat = abi::FileStat::default();
    let mut caller = abi::Identity::default();
    call(
        abi::FSTAT,
        file.as_raw_fd() as u64,
        (&raw mut stat) as u64,
        0,
    )?;
    call(abi::IDENTITY, (&raw mut caller) as u64, 0, 0)?;
    if stat.kind != 0 || stat.uid != caller.uid {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "foreign native endpoint marker",
        ));
    }
    Ok(stat)
}

fn record(stat: &abi::FileStat) -> String {
    format!("minik-herdr-endpoint-v1:{}:{}\n", stat.node, stat.uid)
}

fn validate(file: &mut File) -> io::Result<abi::FileStat> {
    let stat = identity(file)?;
    let expected = record(&stat);
    if stat.size != expected.len() as u64 {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "not a native endpoint marker",
        ));
    }
    let mut bytes = vec![0u8; expected.len()];
    file.read_exact(&mut bytes)?;
    if bytes != expected.as_bytes() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "not a native endpoint marker",
        ));
    }
    Ok(stat)
}

fn lock(file: &File) -> io::Result<()> {
    file.try_lock().map_err(|error| match error {
        fs::TryLockError::WouldBlock => {
            io::Error::new(io::ErrorKind::WouldBlock, "native endpoint marker is live")
        }
        fs::TryLockError::Error(error) => error,
    })
}

pub(super) struct Marker {
    file: File,
    path: PathBuf,
    node: u64,
    remove_on_drop: bool,
    pending: Option<PathBuf>,
}
impl Marker {
    pub(super) fn reserve(path: &Path) -> io::Result<Self> {
        let (mut file, held_path, pending) =
            match OpenOptions::new().read(true).write(true).open(path) {
                Ok(file) => (file, path.to_path_buf(), None),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    let parent = path
                        .parent()
                        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
                    let temp = parent.join(format!(
                        ".hc-marker-{}-{}",
                        std::process::id(),
                        NEXT_MARKER.fetch_add(1, Ordering::Relaxed)
                    ));
                    (files::private_file(&temp)?, temp, Some(path.to_path_buf()))
                }
                Err(error) => return Err(error),
            };
        let stat = if pending.is_some() {
            identity(&file)?
        } else {
            lock(&file)?;
            validate(&mut file)?
        };
        let marker = Self {
            file,
            path: held_path,
            node: stat.node,
            remove_on_drop: true,
            pending,
        };
        if marker.pending.is_some() {
            lock(&marker.file)?;
            let mut writer = &marker.file;
            writer.write_all(record(&stat).as_bytes())?;
        } else {
            // Retain the checked node and its OFD lock throughout stale-marker reuse.
            call(abi::FD_CHMOD, marker.file.as_raw_fd() as u64, 0o600, 0)?;
        }
        Ok(marker)
    }

    pub(super) fn publish(mut self) -> io::Result<Self> {
        if let Some(path) = self.pending.take() {
            files::rename_noreplace(&self.path, &path)?;
            self.path = path;
        }
        Ok(self)
    }

    fn remove(&self) -> io::Result<()> {
        let path = self
            .path
            .to_str()
            .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        let mut current = abi::FileStat::default();
        match call(
            abi::STAT,
            path.as_ptr() as u64,
            path.len() as u64,
            (&raw mut current) as u64,
        ) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
            Ok(_) => {}
        }
        if current.node != self.node {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "native endpoint marker pathname was replaced",
            ));
        }
        fs::remove_file(&self.path)
    }
}
impl Drop for Marker {
    fn drop(&mut self) {
        if !self.remove_on_drop {
            return;
        }
        if let Err(error) = self.remove() {
            eprintln!(
                "native endpoint marker cleanup failed: {}: {error}",
                self.path.display()
            );
        }
    }
}

pub(super) fn remove(path: &Path) -> io::Result<()> {
    let mut file = match OpenOptions::new().read(true).write(true).open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    lock(&file)?;
    let stat = validate(&mut file)?;
    let mut marker = Marker {
        file,
        path: path.to_path_buf(),
        node: stat.node,
        remove_on_drop: true,
        pending: None,
    };
    let result = marker.remove();
    marker.remove_on_drop = false;
    result
}

pub fn holder_endpoints(legacy: &Path, prefix: &str) -> io::Result<Vec<PathBuf>> {
    let directory = legacy
        .parent()
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    let mut found = Vec::new();
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(found),
        Err(error) => return Err(error),
    };
    for entry in entries {
        let path = entry?.path();
        let text = path
            .to_str()
            .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        if path == legacy || (text.starts_with(prefix) && text.ends_with(".sock")) {
            let mut file = File::open(&path)?;
            validate(&mut file)?;
            found.push(path);
        }
    }
    found.sort();
    Ok(found)
}
