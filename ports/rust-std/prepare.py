#!/usr/bin/env python3
"""Prepare an isolated, pinned Rust std sysroot; never modify rustup's source."""
import argparse
import os
from pathlib import Path
import re
import shutil
import subprocess

COMMIT = "9431e4e320dee2ca9b1ddc393113a8d41d673ad5"
HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent


def replace(path, old, new):
    text = path.read_text()
    if text.count(old) != 1:
        raise RuntimeError(f"Rust source seam changed: {path}: {old!r}")
    path.write_text(text.replace(old, new))


def local_io(library):
    sys = library / "std/src/sys"
    for area in ("fd", "fs", "pipe", "paths"):
        shutil.copyfile(HERE / "src" / f"{area}.rs", sys / area / "minik.rs")
        export = "use minik as imp;" if area in ("fs", "paths") else "pub use minik::*;"
        if area == "fs":
            export += "\n        pub(crate) use minik::path_text;"
        replace(sys / area / "mod.rs", "cfg_select! {\n",
                'cfg_select! {\n    target_os = "minik" => {\n'
                f'        mod minik;\n        {export}\n    }}\n')
    shutil.copyfile(HERE / "src/is_terminal.rs", sys / "io/is_terminal/minik.rs")
    replace(sys / "io/mod.rs", "    cfg_select! {\n",
            '    cfg_select! {\n        target_os = "minik" => {\n'
            '            mod minik;\n            pub use minik::*;\n        }\n')
    process = sys / "process/minik.rs"
    shutil.copyfile(sys / "process/unsupported.rs", process)
    replace(process, '    cwd: Option<OsString>,\n',
            '    cwd: Option<OsString>,\n    session_flags: u64,\n')
    replace(process, '            cwd: None,\n',
            '            cwd: None,\n            session_flags: 0,\n')
    replace(process, '    pub fn arg(&mut self, arg: &OsStr) {\n',
            '    pub fn new_session(&mut self, enabled: bool) {\n'
            '        self.session_flags = (self.session_flags & !1) | u64::from(enabled);\n'
            '    }\n\n'
            '    pub fn large_native(&mut self, enabled: bool) {\n'
            '        self.session_flags = (self.session_flags & !2) | (u64::from(enabled) << 1);\n'
            '    }\n\n'
            '    pub fn private_native(&mut self, enabled: bool) {\n'
            '        self.session_flags = (self.session_flags & !4) | (u64::from(enabled) << 2);\n'
            '    }\n\n'
            '    pub fn arg(&mut self, arg: &OsStr) {\n')
    public = library / "std/src/process.rs"
    with public.open("a") as output:
        output.write("\n" + (HERE / "src/process-fd.rs").read_text())
        output.write('\n#[cfg(target_os = "minik")]\nimpl Command {\n'
            '    #[unstable(feature = "minik_process", issue = "none")]\n'
            '    pub fn new_session(&mut self, enabled: bool) -> &mut Command {\n'
            '        self.inner.new_session(enabled);\n        self\n    }\n'
            '    #[unstable(feature = "minik_process", issue = "none")]\n'
            '    pub fn large_native(&mut self, enabled: bool) -> &mut Command {\n'
            '        self.inner.large_native(enabled);\n        self\n    }\n'
            '    /// Opt into the separately authorized private native image profile for this spawn.\n'
            '    #[unstable(feature = "minik_process", issue = "none")]\n'
            '    pub fn private_native(&mut self, enabled: bool) -> &mut Command {\n'
            '        self.inner.private_native(enabled);\n        self\n    }\n}\n'
            '#[cfg(target_os = "minik")]\nimpl ExitStatus {\n'
            '    #[unstable(feature = "minik_process", issue = "none")]\n'
            '    pub fn native_signal(&self) -> Option<i32> {\n'
            '        self.0.native_signal()\n    }\n}\n')
    replace(sys / "process/mod.rs", "cfg_select! {\n",
            'cfg_select! {\n    target_os = "minik" => {\n'
            '        mod minik;\n        use minik as imp;\n    }\n')
    replace(process, '        pipe.diverge()\n',
            '        use crate::sys::FromInner;\n'
            '        Stdio::InheritFile(File::from_inner(pipe))\n')
    replace(process,
            '        _default: Stdio,\n        _needs_stdin: bool,\n'
            '    ) -> io::Result<(Process, StdioPipes)> {\n        unsupported()\n',
            '        default: Stdio,\n        needs_stdin: bool,\n'
            '    ) -> io::Result<(Process, StdioPipes)> {\n        spawn_native(self, default, needs_stdin)\n')
    replace(process, 'pub fn output(_cmd: &mut Command) -> io::Result<(ExitStatus, Vec<u8>, Vec<u8>)> {\n'
            '    unsupported()\n',
            'pub fn output(cmd: &mut Command) -> io::Result<(ExitStatus, Vec<u8>, Vec<u8>)> {\n'
            '    output_native(cmd)\n')
    replace(process, '    _stdout: &mut Vec<u8>,\n    _err: ChildPipe,\n    _stderr: &mut Vec<u8>,\n',
            '    stdout: &mut Vec<u8>,\n    err: ChildPipe,\n    stderr: &mut Vec<u8>,\n')
    replace(process, '    match out.diverge() {}\n', '    read_output_native(out, stdout, err, stderr)\n')
    replace(process, '    panic!("no pids on this platform")\n',
            '    let pid = crate::sys::checked(unsafe { crate::sys::syscall(234, 0, 0, 0, 0) })\n'
            '        .expect("Minik SELF_PID");\n'
            '    u32::try_from(pid).expect("Minik SELF_PID exceeds std u32")\n')
    text = process.read_text()
    start = text.index('#[derive(PartialEq, Eq, Clone, Copy, Debug, Default)]\npub struct ExitStatus')
    end = text.index('pub struct CommandArgs', start)
    process.write_text(text[:start] + text[end:] + "\n" + (HERE / "src/process.rs").read_text())
    replace(library / "std/src/os/mod.rs", '#[cfg(any(\n    unix,\n',
            '#[cfg(any(\n    target_os = "minik",\n    unix,\n')
    raw = library / "std/src/os/fd/raw.rs"
    replace(library / "std/src/os/fd/mod.rs",
            '#[cfg(not(target_os = "trusty"))]\nmod net;',
            '#[cfg(not(any(target_os = "minik", target_os = "trusty")))]\nmod net;')
    replace(raw, '#[cfg(any(target_os = "wasi", target_os = "web"))]\n',
            '#[cfg(any(target_os = "minik", target_os = "wasi", target_os = "web"))]\n')
    text = raw.read_text()
    for name, number in (("STDIN", 0), ("STDOUT", 1), ("STDERR", 2)):
        old = f"libc::{name}_FILENO"
        if text.count(old) != 2:
            raise RuntimeError(f"stdio fd seam changed: {name}")
        text = text.replace(old, f'cfg_select! {{ target_os = "minik" => {number}, _ => {old} }}')
    raw.write_text(text)
    owned = library / "std/src/os/fd/owned.rs"
    replace(owned, '    target_os = "motor"\n)))]\n',
            '    target_os = "motor",\n    target_os = "minik"\n)))]\n')
    replace(owned, '        cfg_select! {\n            any(\n',
            '        cfg_select! {\n            target_os = "minik" => {\n'
            '                let fd = crate::sys::checked(unsafe {\n'
            '                    crate::sys::syscall(294, self.as_raw_fd() as u64, 0, 0, 0)\n'
            '                })?;\n                Ok(unsafe { OwnedFd::from_raw_fd(fd as RawFd) })\n'
            '            }\n            any(\n')
    replace(owned, '#[cfg(not(target_os = "hermit"))]\n',
            '#[cfg(not(any(target_os = "minik", target_os = "hermit")))]\n')
    replace(owned, '            #[cfg(target_os = "hermit")]\n',
            '            #[cfg(target_os = "minik")]\n'
            '            rtassert!(crate::sys::syscall(29, self.fd.as_inner() as u64, 0, 0, 0) >= 0);\n'
            '            #[cfg(target_os = "hermit")]\n')
    text = owned.read_text()
    pattern = r'#\[cfg\(not\(target_os = "trusty"\)\)\]\n(impl [^\n]*crate::net::[^\n]*\{)'
    text, count = re.subn(pattern,
        '#[cfg(not(any(target_os = "minik", target_os = "trusty")))]\n' + r'\1', text)
    if count != 9:
        raise RuntimeError(f"network fd conversions seam changed: {count}")
    owned.write_text(text)
    replace(owned, '#[cfg(not(target_os = "trusty"))]\nunsafe_impl_fd_asrefs!(\n',
            '#[cfg(target_os = "minik")]\nunsafe_impl_fd_asrefs!(crate::fs::File);\n\n'
            '#[cfg(not(any(target_os = "minik", target_os = "trusty")))]\nunsafe_impl_fd_asrefs!(\n')


def prepare(toolchain, destination, driver="rustc", with_local_io=False):
    rustc = subprocess.check_output(["rustup", "which", "--toolchain", toolchain, "rustc"], text=True).strip()
    identity = subprocess.check_output([rustc, "-Vv"], text=True)
    if f"commit-hash: {COMMIT}\n" not in identity:
        raise RuntimeError(f"requires Rust commit {COMMIT}; got:\n{identity}")
    original = Path(subprocess.check_output([rustc, "--print", "sysroot"], text=True).strip())
    source = original / "lib/rustlib/src/rust/library"
    if not source.is_dir():
        raise RuntimeError(f"rust-src missing for {toolchain}")
    marker = destination / ".minik-std-sysroot"
    if destination.exists() and (not marker.is_file() or marker.read_text() != COMMIT):
        raise RuntimeError(f"refusing to overwrite a sysroot not created by this script: {destination}")
    destination.mkdir(parents=True, exist_ok=True)
    marker.write_text(COMMIT)
    for name in ("bin", "libexec", "share"):
        if (original / name).exists() and not (destination / name).exists():
            (destination / name).symlink_to(original / name, target_is_directory=True)
    lib = destination / "lib"
    lib.mkdir(exist_ok=True)
    for item in (original / "lib").iterdir():
        if item.name != "rustlib" and not (lib / item.name).exists():
            (lib / item.name).symlink_to(item, target_is_directory=item.is_dir())
    rustlib = lib / "rustlib"
    rustlib.mkdir(exist_ok=True)
    for item in (original / "lib/rustlib").iterdir():
        if item.name != "src" and not (rustlib / item.name).exists():
            (rustlib / item.name).symlink_to(item, target_is_directory=item.is_dir())
    library = rustlib / "src/rust/library"
    shutil.copytree(source, library, dirs_exist_ok=True)
    sys = library / "std/src/sys"
    for area in ("pal", "thread", "time", "alloc", "stdio", "random", "args", "env"):
        shutil.copyfile(HERE / "src" / f"{area}.rs", sys / area / "minik.rs")
        exports = {"pal": "pub use minik::*;", "thread": "pub use minik::*;",
                   "time": "use minik as imp;", "alloc": "use minik as imp;",
                   "stdio": "pub use minik::*;", "random": "pub use minik::fill_bytes;",
                   "args": "pub use minik::*;", "env": "pub use minik::*;"}[area]
        suffix = "    any(\n" if area == "alloc" else ""
        replace(sys / area / "mod.rs", "cfg_select! {\n" + suffix,
                'cfg_select! {\n    target_os = "minik" => {\n        mod minik;\n        ' + exports + "\n    }\n" + suffix)
    shutil.copyfile(HERE / "src/futex.rs", sys / "sync/futex/minik.rs")
    shutil.copyfile(HERE / "src/error.rs", sys / "io/error/minik.rs")
    replace(sys / "io/error/mod.rs", "cfg_select! {\n",
            'cfg_select! {\n    target_os = "minik" => {\n        mod minik;\n        pub use minik::*;\n    }\n')
    replace(sys / "sync/futex/mod.rs", "cfg_select! {\n",
            'cfg_select! {\n    target_os = "minik" => {\n        mod minik;\n        pub use minik::*;\n    }\n')
    for area in ("mutex", "condvar", "once", "rwlock", "thread_parking"):
        replace(sys / f"sync/{area}/mod.rs", '        target_os = "linux",\n',
                '        target_os = "minik",\n        target_os = "linux",\n')
    shutil.copyfile(HERE / "src/tls.rs", sys / "thread_local/key/minik.rs")
    tls = sys / "thread_local/mod.rs"
    replace(tls, '        any(target_os = "hermit", target_os = "xous") => {',
            '        any(target_os = "minik", target_os = "hermit", target_os = "xous") => {')
    replace(tls, 'pub(crate) mod key {\n    cfg_select! {\n',
            'pub(crate) mod key {\n    cfg_select! {\n        target_os = "minik" => {\n'
            '            mod racy;\n            mod minik;\n'
            '            pub(super) use racy::LazyKey;\n'
            '            pub(super) use minik::{Key, get, set};\n'
            '            pub(crate) use minik::run_dtors;\n'
            '            use minik::{create, destroy};\n        }\n')
    replace(library / "std/build.rs", '    if target_os == "linux"\n',
            '    if target_os == "minik"\n        || target_os == "linux"\n')
    # build-std injects restricted_std without executing std/build.rs.
    replace(library / "std/src/lib.rs",
            '#![cfg_attr(not(restricted_std), stable(feature = "rust1", since = "1.0.0"))]',
            '#![cfg_attr(any(not(restricted_std), target_os = "minik"), stable(feature = "rust1", since = "1.0.0"))]')
    replace(library / "std/src/lib.rs", '    restricted_std,\n    unstable(\n',
            '    all(restricted_std, not(target_os = "minik")),\n    unstable(\n')
    replace(sys / "exit.rs", '        target_os = "hermit" => unsafe { hermit_abi::exit(code) },',
            '        target_os = "minik" => {\n'
            '            unsafe { crate::sys::pal::syscall(3, code as u64, 0, 0, 0) };\n'
            '            crate::intrinsics::abort_immediate()\n        }\n'
            '        target_os = "hermit" => unsafe { hermit_abi::exit(code) },')
    if with_local_io:
        local_io(library)
    compiler = Path(rustc) if driver == "rustc" else Path(rustc).with_name("clippy-driver")
    if not compiler.is_file():
        raise RuntimeError(f"compiler driver missing: {compiler}")
    wrapper = destination.parent / ("rustc-minik" if driver == "rustc" else "clippy-minik")
    version = (f'case "$1" in --version|-V|-vV|-Vv)\n'
               f'  exec "{rustc}" --sysroot "{destination}" "$@" ;;\nesac\n') if driver == "clippy" else ""
    wrapper.write_text(f'#!/bin/sh\n{version}exec "{compiler}" --sysroot "{destination}" "$@"\n')
    wrapper.chmod(0o755)
    print(wrapper)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--toolchain", default="nightly")
    parser.add_argument("--driver", choices=("rustc", "clippy"), default="rustc")
    parser.add_argument("--local-io", action="store_true",
                        help="opt into the separate native descriptor/filesystem unit")
    parser.add_argument("--sysroot", type=Path, default=ROOT / "build/rust-std/sysroot")
    args = parser.parse_args()
    prepare(args.toolchain, args.sysroot.resolve(), args.driver, args.local_io)
