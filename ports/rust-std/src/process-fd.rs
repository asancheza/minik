#[cfg(target_os = "minik")]
#[unstable(feature = "minik_process", issue = "none")]
impl From<ChildStdin> for crate::os::fd::OwnedFd {
    fn from(stream: ChildStdin) -> Self {
        use crate::sys::IntoInner;
        stream.inner.into_inner()
    }
}

#[cfg(target_os = "minik")]
#[unstable(feature = "minik_process", issue = "none")]
impl From<ChildStdout> for crate::os::fd::OwnedFd {
    fn from(stream: ChildStdout) -> Self {
        use crate::sys::IntoInner;
        stream.inner.into_inner()
    }
}

#[cfg(target_os = "minik")]
#[unstable(feature = "minik_process", issue = "none")]
impl From<ChildStderr> for crate::os::fd::OwnedFd {
    fn from(stream: ChildStderr) -> Self {
        use crate::sys::IntoInner;
        stream.inner.into_inner()
    }
}
