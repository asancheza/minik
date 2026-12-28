"""Apply the Minik backend to the original, checksum-pinned interprocess crate."""
import hashlib
import shutil
import tarfile


def stage_interprocess(root, stage, registry, lock):
    package = next(item for item in lock["package"] if item["name"] == "interprocess")
    if package["version"] != "2.4.4":
        raise ValueError("original interprocess lock changed")
    archive = registry.parents[2] / "cache" / registry.parent.name / "interprocess-2.4.4.crate"
    if hashlib.sha256(archive.read_bytes()).hexdigest() != package["checksum"]:
        raise ValueError("interprocess archive checksum mismatch")
    dependency = stage / "minik-dependencies/interprocess"
    with tarfile.open(archive) as files:
        files.extractall(dependency.parent, filter="data")
    (dependency.parent / "interprocess-2.4.4").rename(dependency)
    source = dependency / "src"

    def replace(path, old, new, count=1):
        file = source / path
        text = file.read_text()
        if text.count(old) != count:
            raise ValueError(f"interprocess seam changed: {path}: {old!r}")
        file.write_text(text.replace(old, new))

    replace("platform_check.rs", "not(any(windows, unix))",
            'not(any(windows, unix, target_os = "minik"))')
    replace("lib.rs", "pub mod os {", 'pub mod os {\n    #[cfg(target_os = "minik")]\n    pub mod minik;')
    replace("macros.rs", "        #[cfg(windows)]\n        use $crate",
            '        #[cfg(target_os = "minik")]\n'
            '        use $crate::os::minik::$($osmod)::+::{$($orig $(as $into)?,)*};\n'
            "        #[cfg(windows)]\n        use $crate")
    replace("local_socket/enumdef.rs", "            #[cfg(windows)]\n            $ty::",
            '            #[cfg(target_os = "minik")]\n'
            '            $ty::Native(arm) => dispatch!(@arm $nm $e),\n'
            "            #[cfg(windows)]\n            $ty::")
    replace("local_socket/enumdef.rs", "        pub enum $nm {",
            '        pub enum $nm {\n            #[cfg(target_os = "minik")]\n'
            '            Native(minik_impl::$nm),')
    replace("local_socket/enumdef.rs", "        impl $crate::Sealed for $nm {}",
            "        impl $crate::Sealed for $nm {}\n"
            '        #[cfg(target_os = "minik")]\n'
            '        impl From<minik_impl::$nm> for $nm {\n'
            '            fn from(value: minik_impl::$nm) -> Self { Self::Native(value) }\n'
            '        }')
    for path in ("local_socket/listener/enum.rs", "local_socket/stream/enum.rs"):
        file = source / path
        file.write_text('#[cfg(target_os = "minik")]\n'
                        'use crate::os::minik::local_socket as minik_impl;\n' + file.read_text())
    replace("local_socket/stream/enum.rs", "            #[cfg(unix)]\n            Stream::UdSocket(s)",
            '            #[cfg(target_os = "minik")]\n'
            '            Stream::Native(s) => {\n'
            '                let (rh, sh) = s.split();\n'
            '                (RecvHalf::Native(rh), SendHalf::Native(sh))\n'
            '            }\n            #[cfg(unix)]\n            Stream::UdSocket(s)')
    replace("local_socket/stream/enum.rs", "            #[cfg(unix)]\n            (RecvHalf::UdSocket",
            '            #[cfg(target_os = "minik")]\n'
            '            (RecvHalf::Native(rh), SendHalf::Native(sh)) => {\n'
            '                minik_impl::Stream::reunite(rh, sh)\n'
            '                    .map(From::from).map_err(|e| e.convert_halves())\n'
            '            }\n            #[cfg(unix)]\n            (RecvHalf::UdSocket')
    replace("local_socket/name/inner.rs", "#[cfg(unix)]\nuse std::ffi::OsStr;",
            '#[cfg(any(unix, target_os = "minik"))]\nuse std::ffi::OsStr;')
    replace("local_socket/name/inner.rs", "pub(crate) enum NameInner<'s> {",
            'pub(crate) enum NameInner<\'s> {\n    #[cfg(target_os = "minik")]\n'
            "    MinikPath(Cow<'s, OsStr>),")
    replace("local_socket/name/inner.rs", "        // FUTURE make const",
            '        #[cfg(target_os = "minik")]\n'
            '        { Self::MinikPath(Cow::default()) }\n        // FUTURE make const')
    replace("local_socket/name/inner.rs", "        match $var {",
            '        match $var {\n            #[cfg(target_os = "minik")]\n'
            '            NameInner::MinikPath($nm) => NameInner::MinikPath($e),')
    for method, value in (("is_namespaced", "false"), ("is_path", "true")):
        replace("local_socket/name/inner.rs",
                f"    pub const fn {method}(&self) -> bool {{\n        match self {{",
                f'    pub const fn {method}(&self) -> bool {{\n        match self {{\n'
                f'            #[cfg(target_os = "minik")]\n            Self::MinikPath(..) => {value},')
    for path in ("local_socket/peer_creds.rs", "local_socket/name/type.rs",
                 "local_socket/name/to_name.rs"):
        file = source / path
        text = file.read_text().replace("#[cfg(unix)]", '#[cfg(any(unix, target_os = "minik"))]')
        text = text.replace("#[cfg(any(doc, unix))]", '#[cfg(any(doc, unix, target_os = "minik"))]')
        # UID/GID are native u32; libc is only selected on actual Unix.
        if path == "local_socket/peer_creds.rs":
            text = text.replace('#[cfg(any(unix, target_os = "minik"))]\nuse libc',
                                '#[cfg(unix)]\nuse libc')
        file.write_text(text)
    native = source / "os/minik"
    native.mkdir()
    for name in ("native", "files", "endpoint"):
        shutil.copyfile(root / f"ports/herdr-native/{name}.rs", native / f"{name}.rs")
    endpoint = native / "endpoint.rs"
    endpoint.write_text(endpoint.read_text() + """
impl Marker {
    pub(super) fn set_reclaim(&mut self, value: bool) { self.remove_on_drop = value; }
}
""")
    shutil.copyfile(root / "ports/herdr-native/interprocess.rs", native / "local_socket.rs")
    (source / "os/minik.rs").write_text("""
mod native;
mod files;
mod endpoint;
pub mod local_socket;
pub mod unnamed_pipe {
    pub type Recver = std::fs::File;
    pub type Sender = std::fs::File;
    pub fn pipe_impl() -> std::io::Result<(crate::unnamed_pipe::Sender, crate::unnamed_pipe::Recver)> {
        use std::os::fd::FromRawFd;
        let mut pair = [0u64; 2];
        super::native::call(minik_abi::FD_PIPE, pair.as_mut_ptr() as u64, 0, 0)?;
        // Both descriptors were returned by FD_PIPE and transfer ownership to File.
        let reader = unsafe { std::fs::File::from_raw_fd(pair[0] as i32) };
        let writer = unsafe { std::fs::File::from_raw_fd(pair[1] as i32) };
        Ok((crate::unnamed_pipe::Sender(writer), crate::unnamed_pipe::Recver(reader)))
    }
}
""")
    manifest = dependency / "Cargo.toml"
    manifest.write_text(manifest.read_text() +
                        '\n[target.\'cfg(target_os = "minik")\'.dependencies]\n'
                        f'minik-abi = {{ path = "{root / "abi"}" }}\nsha2 = "0.10"\n[workspace]\n')
    manifest = stage / "Cargo.toml"
    manifest.write_text(manifest.read_text().replace(
        "[patch.crates-io]", '[patch.crates-io]\ninterprocess = { path = "minik-dependencies/interprocess" }', 1))
    stage_ctrlc(root, stage, registry, lock)
    return package["checksum"]


def stage_ctrlc(root, stage, registry, lock):
    package = next(item for item in lock["package"] if item["name"] == "ctrlc")
    if package["version"] != "3.5.2":
        raise ValueError("original ctrlc lock changed")
    archive = registry.parents[2] / "cache" / registry.parent.name / "ctrlc-3.5.2.crate"
    if hashlib.sha256(archive.read_bytes()).hexdigest() != package["checksum"]:
        raise ValueError("ctrlc archive checksum mismatch")
    dependency = stage / "minik-dependencies/ctrlc"
    with tarfile.open(archive) as files:
        files.extractall(dependency.parent, filter="data")
    (dependency.parent / "ctrlc-3.5.2").rename(dependency)
    platform = dependency / "src/platform"
    (platform / "mod.rs").write_text((platform / "mod.rs").read_text() +
                                   '\n#[cfg(target_os = "minik")]\nmod minik;\n'
                                   '#[cfg(target_os = "minik")]\npub use minik::*;\n')
    shutil.copyfile(root / "ports/herdr-native/ctrlc.rs", platform / "minik.rs")
    shutil.copyfile(root / "ports/herdr-native/native.rs", platform / "minik-native.rs")
    source = dependency / "src/lib.rs"
    text = source.read_text()
    seam = ".map_err(Error::System)?;"
    if text.count(seam) != 1:
        raise ValueError("ctrlc thread-spawn seam changed")
    source.write_text(text.replace(seam, """.map_err(|error| {
            #[cfg(target_os = "minik")]
            if let Err(rollback) = platform::rollback_os_handler() {
                eprintln!("Minik ctrlc installation rollback failed: {rollback}");
            }
            Error::System(error)
        })?;"""))
    source.write_text(source.read_text() + '''
#[cfg(target_os = "minik")]
pub fn minik_delivered_signals() -> u64 { platform::delivered_signals() }
#[cfg(target_os = "minik")]
pub fn minik_prepare_signals() -> std::io::Result<()> { platform::prepare_os_handler() }
''')
    manifest = dependency / "Cargo.toml"
    manifest.write_text(manifest.read_text() +
                        '\n[target.\'cfg(target_os = "minik")\'.dependencies]\n'
                        f'minik-abi = {{ path = "{root / "abi"}" }}\n[workspace]\n')
    manifest = stage / "Cargo.toml"
    manifest.write_text(manifest.read_text().replace(
        "[patch.crates-io]", '[patch.crates-io]\nctrlc = { path = "minik-dependencies/ctrlc" }', 1))
