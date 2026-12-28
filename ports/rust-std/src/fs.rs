use crate::ffi::OsString;
use crate::fs::TryLockError;
use crate::io::{self, BorrowedCursor, IoSlice, IoSliceMut, SeekFrom};
use crate::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, IntoRawFd, RawFd};
use crate::path::{Path, PathBuf};
use crate::sys::fd::FileDesc;
pub use crate::sys::fs::common::{Dir, ExtraHomeDirs, ExtraMediaDirs};
use crate::sys::pal::{checked, syscall, unsupported};
use crate::sys::time::SystemTime;
use crate::sys::{AsInner, FromInner, IntoInner};

#[derive(Debug)]
pub struct File(FileDesc);

#[derive(Clone, Debug, Default)]
#[repr(C)]
pub struct FileAttr {
    node: u64,
    size: u64,
    kind: u64,
    uid: u32,
    gid: u32,
    mode: u64,
}
const _: () = assert!(core::mem::size_of::<FileAttr>() == 40);

#[derive(Debug)]
pub struct ReadDir {
    path: PathBuf,
    index: u64,
    done: bool,
}

#[derive(Debug)]
pub struct DirEntry {
    path: PathBuf,
    name: OsString,
}

#[derive(Clone, Debug, Default)]
pub struct OpenOptions {
    read: bool,
    write: bool,
    append: bool,
    truncate: bool,
    create: bool,
    create_new: bool,
    pub(super) nofollow: bool,
}

#[derive(Copy, Clone, Debug, Default)]
pub struct FileTimes {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilePermissions(u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FileType(u64);

#[derive(Debug)]
pub struct DirBuilder {}

pub fn path_text(path: &Path) -> io::Result<&str> {
    let text = path
        .to_str()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Minik paths require UTF-8"))?;
    if text.is_empty() || text.as_bytes().contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid Minik path",
        ));
    }
    Ok(text)
}

fn path_call(number: u64, path: &Path, c: u64, d: u64) -> io::Result<usize> {
    let text = path_text(path)?;
    checked(unsafe { syscall(number, text.as_ptr() as u64, text.len() as u64, c, d) })
}

impl FileAttr {
    pub fn size(&self) -> u64 {
        self.size
    }
    pub fn perm(&self) -> FilePermissions {
        FilePermissions(self.mode)
    }
    pub fn file_type(&self) -> FileType {
        FileType(self.kind)
    }
    pub fn modified(&self) -> io::Result<SystemTime> {
        unsupported()
    }
    pub fn accessed(&self) -> io::Result<SystemTime> {
        unsupported()
    }
    pub fn created(&self) -> io::Result<SystemTime> {
        unsupported()
    }
}

impl FilePermissions {
    pub fn readonly(&self) -> bool {
        self.0 & 0o222 == 0
    }
    pub fn set_readonly(&mut self, readonly: bool) {
        if readonly {
            self.0 &= !0o222;
        } else {
            self.0 |= 0o222;
        }
    }
}

impl FileType {
    pub fn is_dir(&self) -> bool {
        self.0 == 1
    }
    pub fn is_file(&self) -> bool {
        self.0 == 0
    }
    pub fn is_symlink(&self) -> bool {
        false
    }
}

impl FileTimes {
    pub fn set_accessed(&mut self, _: SystemTime) {}
    pub fn set_modified(&mut self, _: SystemTime) {}
}

impl ReadDir {
    pub fn dir(&self) -> io::Result<Dir> {
        Dir::open_for_traversal(&self.path)
    }
}

impl Iterator for ReadDir {
    type Item = io::Result<DirEntry>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        #[repr(C)]
        struct Entry {
            name: [u8; 48],
            kind: u64,
            size: u64,
        }
        let mut entry = Entry {
            name: [0; 48],
            kind: 0,
            size: 0,
        };
        match path_call(7, &self.path, self.index, (&raw mut entry) as u64) {
            Ok(0) => {
                self.done = true;
                None
            }
            Ok(1) => {
                self.index += 1;
                let len = entry.name.iter().position(|&b| b == 0).unwrap_or(48);
                Some(
                    crate::str::from_utf8(&entry.name[..len])
                        .map(|name| DirEntry {
                            path: self.path.clone(),
                            name: name.into(),
                        })
                        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e)),
                )
            }
            Ok(_) => {
                self.done = true;
                Some(Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "invalid Minik directory result",
                )))
            }
            Err(e) => {
                self.done = true;
                Some(Err(e))
            }
        }
    }
}

impl DirEntry {
    pub fn path(&self) -> PathBuf {
        self.path.join(&self.name)
    }
    pub fn file_name(&self) -> OsString {
        self.name.clone()
    }
    pub fn metadata(&self) -> io::Result<FileAttr> {
        lstat(&self.path())
    }
    pub fn file_type(&self) -> io::Result<FileType> {
        self.metadata().map(|m| m.file_type())
    }
}

impl OpenOptions {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn read(&mut self, value: bool) {
        self.read = value;
    }
    pub fn write(&mut self, value: bool) {
        self.write = value;
    }
    pub fn append(&mut self, value: bool) {
        self.append = value;
    }
    pub fn truncate(&mut self, value: bool) {
        self.truncate = value;
    }
    pub fn create(&mut self, value: bool) {
        self.create = value;
    }
    pub fn create_new(&mut self, value: bool) {
        self.create_new = value;
    }
    pub fn nofollow(&mut self, value: bool) {
        self.nofollow = value;
    }
}

impl File {
    pub fn open(path: &Path, opts: &OpenOptions) -> io::Result<Self> {
        if (!opts.read && !opts.write && !opts.append)
            || ((opts.create || opts.truncate || opts.create_new) && !opts.write && !opts.append)
            || (opts.truncate && opts.append && !opts.create_new)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid Minik open options",
            ));
        }
        // The native filesystem has no symlink nodes or symlink creation API.
        let flags = u64::from(opts.read)
            | (u64::from(opts.write || opts.append) << 1)
            | (u64::from(opts.create || opts.create_new) << 2)
            | (u64::from(opts.truncate && !opts.create_new) << 3)
            | (u64::from(opts.append) << 4)
            | (u64::from(opts.create_new) << 5);
        let fd = path_call(26, path, flags, 0)?;
        Ok(Self(unsafe { FileDesc::from_raw_fd(fd as RawFd) }))
    }
    pub fn file_attr(&self) -> io::Result<FileAttr> {
        let mut attr = FileAttr::default();
        checked(unsafe { syscall(131, self.as_raw_fd() as u64, (&raw mut attr) as u64, 0, 0) })?;
        Ok(attr)
    }
    pub fn fsync(&self) -> io::Result<()> {
        checked(unsafe { syscall(233, self.as_raw_fd() as u64, 0, 0, 0) }).map(|_| ())
    }
    pub fn datasync(&self) -> io::Result<()> {
        self.fsync()
    }
    pub fn try_lock(&self) -> Result<(), TryLockError> {
        match checked(unsafe { syscall(113, self.as_raw_fd() as u64, 1, 0, 0) }) {
            Ok(_) => Ok(()),
            Err(e) if e.raw_os_error() == Some(-11) => Err(TryLockError::WouldBlock),
            Err(e) => Err(TryLockError::Error(e)),
        }
    }
    pub fn lock(&self) -> io::Result<()> {
        // There is no native blocking lock wait/wakeup contract.
        unsupported()
    }
    pub fn lock_shared(&self) -> io::Result<()> {
        unsupported()
    }
    pub fn try_lock_shared(&self) -> Result<(), TryLockError> {
        Err(TryLockError::Error(io::Error::UNSUPPORTED_PLATFORM))
    }
    pub fn unlock(&self) -> io::Result<()> {
        checked(unsafe { syscall(113, self.as_raw_fd() as u64, 0, 0, 0) }).map(|_| ())
    }
    pub fn truncate(&self, size: u64) -> io::Result<()> {
        checked(unsafe { syscall(232, self.as_raw_fd() as u64, size, 0, 0) }).map(|_| ())
    }
    pub fn read(&self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf)
    }
    pub fn read_buf(&self, buf: BorrowedCursor<'_, u8>) -> io::Result<()> {
        self.0.read_buf(buf)
    }
    pub fn read_vectored(&self, bufs: &mut [IoSliceMut<'_>]) -> io::Result<usize> {
        self.0.read_vectored(bufs)
    }
    pub fn is_read_vectored(&self) -> bool {
        false
    }
    pub fn write(&self, buf: &[u8]) -> io::Result<usize> {
        self.0.write(buf)
    }
    pub fn write_vectored(&self, bufs: &[IoSlice<'_>]) -> io::Result<usize> {
        self.0.write_vectored(bufs)
    }
    pub fn is_write_vectored(&self) -> bool {
        false
    }
    pub fn flush(&self) -> io::Result<()> {
        Ok(())
    }
    pub fn seek(&self, pos: SeekFrom) -> io::Result<u64> {
        let (offset, whence) = match pos {
            SeekFrom::Start(n) => (
                i64::try_from(n).map_err(|_| {
                    io::Error::new(io::ErrorKind::InvalidInput, "Minik seek offset exceeds i64")
                })?,
                0,
            ),
            SeekFrom::Current(n) => (n, 1),
            SeekFrom::End(n) => (n, 2),
        };
        checked(unsafe { syscall(33, self.as_raw_fd() as u64, offset as u64, whence, 0) })
            .map(|n| n as u64)
    }
    pub fn size(&self) -> Option<io::Result<u64>> {
        Some(self.file_attr().map(|m| m.size))
    }
    pub fn tell(&self) -> io::Result<u64> {
        self.seek(SeekFrom::Current(0))
    }
    pub fn duplicate(&self) -> io::Result<Self> {
        self.0.duplicate().map(Self)
    }
    pub fn set_permissions(&self, permissions: FilePermissions) -> io::Result<()> {
        checked(unsafe { syscall(308, self.as_raw_fd() as u64, permissions.0, 0, 0) })
            .map(|_| ())
    }
    pub fn set_times(&self, _: FileTimes) -> io::Result<()> {
        unsupported()
    }
}

impl AsRawFd for File {
    fn as_raw_fd(&self) -> RawFd {
        self.0.as_raw_fd()
    }
}
impl AsFd for File {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}
impl IntoRawFd for File {
    fn into_raw_fd(self) -> RawFd {
        self.0.into_raw_fd()
    }
}
impl AsInner<FileDesc> for File {
    fn as_inner(&self) -> &FileDesc {
        &self.0
    }
}
impl FromInner<FileDesc> for File {
    fn from_inner(fd: FileDesc) -> Self {
        Self(fd)
    }
}
impl IntoInner<FileDesc> for File {
    fn into_inner(self) -> FileDesc {
        self.0
    }
}

impl DirBuilder {
    pub fn new() -> Self {
        Self {}
    }
    pub fn mkdir(&self, path: &Path) -> io::Result<()> {
        path_call(13, path, 0, 0).map(|_| ())
    }
}

pub fn readdir(path: &Path) -> io::Result<ReadDir> {
    if !stat(path)?.file_type().is_dir() {
        return Err(io::Error::from_raw_os_error(-5));
    }
    Ok(ReadDir {
        path: path.to_owned(),
        index: 0,
        done: false,
    })
}
pub fn unlink(path: &Path) -> io::Result<()> {
    if stat(path)?.file_type().is_dir() {
        return Err(io::Error::from_raw_os_error(-6));
    }
    path_call(144, path, 0, 0).map(|_| ())
}
fn rename_call(number: u64, old: &Path, new: &Path) -> io::Result<()> {
    let new = path_text(new)?;
    path_call(number, old, new.as_ptr() as u64, new.len() as u64).map(|_| ())
}
pub fn rename(old: &Path, new: &Path) -> io::Result<()> {
    rename_call(145, old, new)
}
pub fn rename_noreplace(old: &Path, new: &Path) -> io::Result<()> {
    rename_call(272, old, new)
}
pub fn set_perm(path: &Path, perm: FilePermissions) -> io::Result<()> {
    path_call(132, path, perm.0, 0).map(|_| ())
}
pub fn set_perm_nofollow(path: &Path, perm: FilePermissions) -> io::Result<()> {
    set_perm(path, perm)
}
pub fn set_times(_: &Path, _: FileTimes) -> io::Result<()> {
    unsupported()
}
pub fn set_times_nofollow(_: &Path, _: FileTimes) -> io::Result<()> {
    unsupported()
}
pub fn rmdir(path: &Path) -> io::Result<()> {
    if !stat(path)?.file_type().is_dir() {
        return Err(io::Error::from_raw_os_error(-5));
    }
    path_call(144, path, 0, 0).map(|_| ())
}
pub fn remove_dir_all(path: &Path) -> io::Result<()> {
    // READ_DIR uses a live ordinal, which shifts when an earlier child is deleted.
    let entries = readdir(path)?.collect::<io::Result<Vec<_>>>()?;
    for entry in entries {
        let result = (|| {
            if entry.file_type()?.is_dir() {
                remove_dir_all(&entry.path())
            } else {
                unlink(&entry.path())
            }
        })();
        crate::sys::helpers::ignore_notfound(result)?;
    }
    crate::sys::helpers::ignore_notfound(rmdir(path))
}
pub fn exists(path: &Path) -> io::Result<bool> {
    match stat(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}
pub fn readlink(_: &Path) -> io::Result<PathBuf> {
    unsupported()
}
pub fn symlink(_: &Path, _: &Path) -> io::Result<()> {
    unsupported()
}
pub fn link(_: &Path, _: &Path) -> io::Result<()> {
    unsupported()
}
pub fn stat(path: &Path) -> io::Result<FileAttr> {
    let mut attr = FileAttr::default();
    path_call(130, path, (&raw mut attr) as u64, 0)?;
    Ok(attr)
}
pub fn lstat(path: &Path) -> io::Result<FileAttr> {
    stat(path)
}
pub fn canonicalize(_: &Path) -> io::Result<PathBuf> {
    // The kernel resolves paths, but does not return the resolved path.
    unsupported()
}
pub fn copy(_: &Path, _: &Path) -> io::Result<u64> {
    unsupported()
}
