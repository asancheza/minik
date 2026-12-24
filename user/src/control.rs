use crate::*;

pub fn fd_lock(fd: u64, operation: u64) -> Result<()> {
    result(unsafe { raw_syscall(FD_LOCK, fd, operation, 0, 0) }).map(|_| ())
}

pub fn identity() -> Result<Identity> {
    let mut value = Identity::default();
    result(unsafe { raw_syscall(IDENTITY, &mut value as *mut _ as u64, 0, 0, 0) })?;
    Ok(value)
}
pub fn set_identity(uid: u64, gid: u64) -> Result<()> {
    result(unsafe { raw_syscall(SET_IDENTITY, uid, gid, 0, 0) }).map(|_| ())
}
pub fn stat(path: &str) -> Result<FileStat> {
    let mut value = FileStat::default();
    result(unsafe {
        raw_syscall(
            STAT,
            path.as_ptr() as u64,
            path.len() as u64,
            &mut value as *mut _ as u64,
            0,
        )
    })?;
    Ok(value)
}
pub fn fstat(fd: u64) -> Result<FileStat> {
    let mut value = FileStat::default();
    result(unsafe { raw_syscall(FSTAT, fd, &mut value as *mut _ as u64, 0, 0) })?;
    Ok(value)
}
pub fn chmod(path: &str, mode: u64) -> Result<()> {
    result(unsafe { raw_syscall(CHMOD, path.as_ptr() as u64, path.len() as u64, mode, 0) })
        .map(|_| ())
}
pub fn chown(path: &str, uid: u64, gid: u64) -> Result<()> {
    result(unsafe { raw_syscall(CHOWN, path.as_ptr() as u64, path.len() as u64, uid, gid) })
        .map(|_| ())
}
pub fn group_create(parent: u64) -> Result<u64> {
    result(unsafe { raw_syscall(GROUP_CREATE, parent, 0, 0, 0) }).map(|h| h as u64)
}
pub fn group_remove(handle: u64) -> Result<()> {
    result(unsafe { raw_syscall(GROUP_REMOVE, handle, 0, 0, 0) }).map(|_| ())
}
pub fn group_limit(handle: u64, limits: GroupLimits) -> Result<()> {
    result(unsafe { raw_syscall(GROUP_LIMIT, handle, &limits as *const _ as u64, 0, 0) })
        .map(|_| ())
}
pub fn group_attach(pid: u64, handle: u64) -> Result<()> {
    result(unsafe { raw_syscall(GROUP_ATTACH, pid, handle, 0, 0) }).map(|_| ())
}
pub fn group_info(handle: u64) -> Result<GroupInfo> {
    let mut value = GroupInfo::default();
    result(unsafe { raw_syscall(GROUP_INFO, handle, &mut value as *mut _ as u64, 0, 0) })?;
    Ok(value)
}
