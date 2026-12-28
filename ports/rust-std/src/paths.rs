use crate::ffi::{OsStr, OsString};
use crate::path::{Path, PathBuf};
use crate::sys::pal::{checked, syscall};
use crate::{fmt, io};

pub fn getcwd() -> io::Result<PathBuf> {
    let mut bytes = [0u8; 128];
    let count =
        checked(unsafe { syscall(147, bytes.as_mut_ptr() as u64, bytes.len() as u64, 0, 0) })?;
    if count > bytes.len() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Minik cwd exceeds buffer",
        ));
    }
    crate::str::from_utf8(&bytes[..count])
        .map(PathBuf::from)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

pub fn chdir(path: &Path) -> io::Result<()> {
    let path = crate::sys::fs::path_text(path)?;
    checked(unsafe { syscall(146, path.as_ptr() as u64, path.len() as u64, 0, 0) }).map(|_| ())
}

pub struct SplitPaths<'a>(crate::slice::Split<'a, u8, fn(&u8) -> bool>);
pub struct SplitPathsRef<'a>(crate::slice::Split<'a, u8, fn(&u8) -> bool>);

fn delimiter(byte: &u8) -> bool {
    *byte == b':'
}

pub fn split_paths(unparsed: &OsStr) -> SplitPaths<'_> {
    SplitPaths(unparsed.as_encoded_bytes().split(delimiter))
}
pub fn split_paths_ref(unparsed: &OsStr) -> Option<SplitPathsRef<'_>> {
    Some(SplitPathsRef(unparsed.as_encoded_bytes().split(delimiter)))
}
fn path_slice(bytes: &[u8]) -> &Path {
    // Splitting an OsStr at ASCII ':' preserves its encoded-byte boundaries.
    Path::new(unsafe { OsStr::from_encoded_bytes_unchecked(bytes) })
}
impl Iterator for SplitPaths<'_> {
    type Item = PathBuf;
    fn next(&mut self) -> Option<Self::Item> {
        self.0.next().map(|part| path_slice(part).to_owned())
    }
}
impl<'a> Iterator for SplitPathsRef<'a> {
    type Item = &'a Path;
    fn next(&mut self) -> Option<Self::Item> {
        self.0.next().map(path_slice)
    }
}

#[derive(Debug)]
pub struct JoinPathsError;
pub fn join_paths<I, T>(paths: I) -> Result<OsString, JoinPathsError>
where
    I: Iterator<Item = T>,
    T: AsRef<OsStr>,
{
    let mut joined = OsString::new();
    for (index, path) in paths.enumerate() {
        if path.as_ref().as_encoded_bytes().contains(&b':') {
            return Err(JoinPathsError);
        }
        if index != 0 {
            joined.push(":");
        }
        joined.push(path);
    }
    Ok(joined)
}
impl fmt::Display for JoinPathsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Minik PATH entry contains ':'")
    }
}
impl crate::error::Error for JoinPathsError {}

pub fn current_exe() -> io::Result<PathBuf> {
    #[repr(C)]
    struct Executable {
        source: u64,
        node: u64,
        bytes: u64,
        path_len: u64,
        sha256: [u8; 32],
        path: [u8; 128],
    }
    const _: () = assert!(core::mem::size_of::<Executable>() == 192);
    let mut info = Executable {
        source: 0,
        node: 0,
        bytes: 0,
        path_len: 0,
        sha256: [0; 32],
        path: [0; 128],
    };
    let result = checked(unsafe { syscall(303, (&raw mut info) as u64, 0, 0, 0) })?;
    let len = usize::try_from(info.path_len).map_err(io::Error::other)?;
    if result != 0
        || info.source > 1
        || len == 0
        || len > info.path.len()
        || info.path[..len].contains(&0)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid Minik executable identity",
        ));
    }
    crate::str::from_utf8(&info.path[..len])
        .map(PathBuf::from)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}
pub fn temp_dir() -> PathBuf {
    crate::env::var_os("TMPDIR")
        .filter(|v| !v.is_empty())
        .map_or_else(|| "/tmp".into(), PathBuf::from)
}
pub fn home_dir() -> Option<PathBuf> {
    crate::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}
