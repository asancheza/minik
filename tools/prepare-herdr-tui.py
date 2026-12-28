#!/usr/bin/env python3
"""Stage the pinned original TUI with genuine native terminal dependencies."""
import argparse
import hashlib
import io
import json
from pathlib import Path
import shutil
import subprocess
import tarfile
import tomllib
from herdr_interprocess_stage import stage_interprocess
from herdr_tui_platform_stage import stage_platform

ROOT = Path(__file__).resolve().parent.parent
PIN = "fc0f99a5c54e40e60270c4f91c20ebaef03bb924"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", type=Path, required=True)
    parser.add_argument("--crossterm", type=Path, required=True)
    parser.add_argument("--stage", type=Path, required=True)
    parser.add_argument("--runtime-library", type=Path,
                        default=ROOT / "build/herdr-self-native-v2/libminikalloc.a")
    args = parser.parse_args()
    stage = args.stage.resolve()
    if not stage.is_relative_to(ROOT / "build") or stage.exists():
        raise ValueError("select a new private build directory")
    actual = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=args.source, text=True).strip()
    if actual != PIN:
        raise ValueError(f"TUI pin mismatch: {actual}")
    for flags in ([], ["--cached"]):
        subprocess.run(["git", "diff", *flags, "--exit-code"], cwd=args.source, check=True)
    lock = tomllib.loads((args.source / "Cargo.lock").read_text())
    package = next(item for item in lock["package"] if item["name"] == "crossterm"
                   and item["version"] == "0.29.0")
    cached_archive = (args.crossterm.parents[2] / "cache" / args.crossterm.parent.name
                      / "crossterm-0.29.0.crate")
    if hashlib.sha256(cached_archive.read_bytes()).hexdigest() != package["checksum"]:
        raise ValueError("crossterm cache does not match the original lockfile")
    with tarfile.open(cached_archive) as files:
        for member in files.getmembers():
            if member.isfile():
                name = Path(member.name).relative_to("crossterm-0.29.0")
                if (args.crossterm / name).read_bytes() != files.extractfile(member).read():
                    raise ValueError(f"modified crossterm cache file: {name}")
    archive = subprocess.check_output(["git", "archive", PIN], cwd=args.source)
    stage.mkdir(parents=True)
    with tarfile.open(fileobj=io.BytesIO(archive)) as files:
        files.extractall(stage, filter="data")
    dependency = stage / "minik-dependencies/crossterm"
    dependency.parent.mkdir()
    with tarfile.open(cached_archive) as files:
        files.extractall(dependency.parent, filter="data")
    (dependency.parent / "crossterm-0.29.0").rename(dependency)
    manifest = dependency / "Cargo.toml"
    original_manifest = manifest.read_text()
    if 'version = "0.29.0"' not in original_manifest:
        raise ValueError("crossterm must be the pinned 0.29.0")
    manifest.write_text(original_manifest +
                        '\n[target.\'cfg(target_os = "minik")\'.dependencies]\n'
                        f'minik-abi = {{ path = "{ROOT / "abi"}" }}\n[workspace]\n')
    source = dependency / "src"
    def extend(path, addition):
        file = source / path
        file.write_text(file.read_text() + addition)
    extend("lib.rs", '\n#[cfg(target_os = "minik")]\nmod minik;\n')
    for path in ("event.rs", "event/filter.rs"):
        file = source / path
        file.write_text(file.read_text().replace("#[cfg(unix)]", '#[cfg(any(unix, target_os = "minik"))]'))
    file = source / "event/read.rs"
    file.write_text(file.read_text().replace(
        "        let source = source.ok()", '        #[cfg(target_os = "minik")]\n'
        '        let source = crate::minik::MinikEventSource::new();\n\n        let source = source.ok()', 1))
    extend("terminal/sys.rs",
           '\n#[cfg(target_os = "minik")]\npub(crate) use crate::minik::{'
           'disable_raw_mode, enable_raw_mode, is_raw_mode_enabled, size, window_size};\n'
           '#[cfg(all(target_os = "minik", feature = "events"))]\npub use crate::minik::supports_keyboard_enhancement;\n')
    file = source / "terminal.rs"
    file.write_text(file.read_text().replace(
        "    #[cfg(unix)]\n    {\n        Ok(sys::is_raw_mode_enabled())",
        '    #[cfg(any(unix, target_os = "minik"))]\n    {\n        Ok(sys::is_raw_mode_enabled())', 1))
    extend("cursor/sys.rs", '\n#[cfg(all(target_os = "minik", feature = "events"))]\npub use crate::minik::position;\n')
    extend("event/sys.rs", '\n#[cfg(target_os = "minik")]\npub(crate) mod ansi;\n')
    (source / "event/sys/ansi").mkdir()
    (source / "event/sys/ansi.rs").write_text("pub(crate) mod parse;\n")
    shutil.copyfile(source / "event/sys/unix/parse.rs", source / "event/sys/ansi/parse.rs")
    tty = (source / "event/source/unix/tty.rs").read_text()
    original_parser = tty[tty.index("#[derive(Debug)]\nstruct Parser"): ]
    for seam in ("#[derive(Debug)]\nstruct Parser", "impl Default for Parser",
                 "impl Parser", "impl Iterator for Parser"):
        original_parser = original_parser.replace(seam, '#[cfg(feature = "events")]\n' + seam, 1)
    backend = (ROOT / "ports/herdr-native/crossterm.rs").read_text()
    (source / "minik.rs").write_text(backend + "\n" + original_parser)
    root_manifest = stage / "Cargo.toml"
    root_text = root_manifest.read_text()
    tokio_line = next(line for line in root_text.splitlines() if line.startswith("tokio = "))
    tokio = tomllib.loads(tokio_line)["tokio"]
    native_features = [feature for feature in tokio["features"] if feature not in ("process", "signal")]
    root_text = root_text.replace(tokio_line + "\n", "", 1)
    root_text += '\n[target.\'cfg(not(target_os = "minik"))\'.dependencies]\n' + tokio_line + "\n"
    root_text += '\n[target.\'cfg(target_os = "minik")\'.dependencies]\n' \
                 f'tokio = {{ version = "{tokio["version"]}", features = {json.dumps(native_features)} }}\n' \
                 f'minik-abi = {{ path = "{ROOT / "abi"}" }}\n'
    root_manifest.write_text(root_text.replace(
        "[patch.crates-io]", '[patch.crates-io]\ncrossterm = { path = "minik-dependencies/crossterm" }', 1))
    regex_package = next(item for item in lock["package"] if item["name"] == "regex-automata")
    regex_archive = cached_archive.parent / f'regex-automata-{regex_package["version"]}.crate'
    if hashlib.sha256(regex_archive.read_bytes()).hexdigest() != regex_package["checksum"]:
        raise ValueError("regex-automata cache does not match the original lockfile")
    regex_dependency = stage / "minik-dependencies/regex-automata"
    with tarfile.open(regex_archive) as files:
        files.extractall(regex_dependency.parent, filter="data")
    (regex_dependency.parent / f'regex-automata-{regex_package["version"]}').rename(regex_dependency)
    regex_compiler = regex_dependency / "src/nfa/thompson/compiler.rs"
    compiler_text = regex_compiler.read_text()
    seam = "        Utf8State { compiled: Utf8BoundedMap::new(10_000), uncompiled: vec![] }"
    if compiler_text.count(seam) != 1:
        raise ValueError("pinned regex UTF-8 memoization seam changed")
    compiler_text = compiler_text.replace(seam, '''
        // Cache collisions only lose deduplication opportunities, never Unicode transitions.
        let capacity = if cfg!(any(target_os = "minik", feature = "minik-memory-test")) {
            1024
        } else {
            10_000
        };
        Utf8State { compiled: Utf8BoundedMap::new(capacity), uncompiled: vec![] }''')
    seam = "        self.patch(unanchored_prefix.end, compiled.start)?;\n"
    if compiler_text.count(seam) != 1:
        raise ValueError("pinned regex compilation scratch lifetime seam changed")
    compiler_text = compiler_text.replace(seam, seam + '''
        #[cfg(any(target_os = "minik", feature = "minik-memory-test"))]
        {
            // Compilation is complete; these caches are not part of the NFA.
            self.utf8_state.replace(Utf8State::new());
            self.trie_state.replace(RangeTrie::new());
            self.utf8_suffix.replace(Utf8SuffixMap::new(1000));
        }
''')
    seam = "            .build(compiled.start, unanchored_prefix.start)?;\n"
    if compiler_text.count(seam) != 1:
        raise ValueError("pinned regex intermediate-builder lifetime seam changed")
    regex_compiler.write_text(compiler_text.replace(seam, seam + '''
        #[cfg(any(target_os = "minik", feature = "minik-memory-test"))]
        self.builder.replace(Builder::new());
'''))
    regex_builder = regex_dependency / "src/nfa/thompson/builder.rs"
    builder_text = regex_builder.read_text()
    seam = "        let mut nfa = nfa::Inner::default();\n"
    if builder_text.count(seam) != 1:
        raise ValueError("pinned regex final-state reservation seam changed")
    regex_builder.write_text(builder_text.replace(seam, seam + '''
        #[cfg(any(target_os = "minik", feature = "minik-memory-test"))]
        nfa.reserve_states(self.states.iter().filter(|state| state.goto().is_none()).count());
'''))
    regex_nfa = regex_dependency / "src/nfa/thompson/nfa.rs"
    nfa_text = regex_nfa.read_text()
    seam = "    pub(super) fn add(&mut self, state: State) -> StateID {\n"
    if nfa_text.count(seam) != 1:
        raise ValueError("pinned regex final-state allocation seam changed")
    regex_nfa.write_text(nfa_text.replace(seam, '''
    #[cfg(any(target_os = "minik", feature = "minik-memory-test"))]
    pub(super) fn reserve_states(&mut self, count: usize) {
        self.states.reserve_exact(count);
    }

''' + seam))
    regex_meta = regex_dependency / "src/meta/regex.rs"
    meta_text = regex_meta.read_text()
    for old, new in (
        ("self.onepass_size_limit.unwrap_or(Some(1 * (1 << 20)))",
         'self.onepass_size_limit.unwrap_or(Some(if cfg!(any(target_os = "minik", feature = "minik-memory-test")) { 32 * 1024 } else { 1 * (1 << 20) }))'),
        ("self.hybrid_cache_capacity.unwrap_or(2 * (1 << 20))",
         'self.hybrid_cache_capacity.unwrap_or(if cfg!(any(target_os = "minik", feature = "minik-memory-test")) { 32 * 1024 } else { 2 * (1 << 20) })'),
        ("self.dfa_size_limit.unwrap_or(Some(40 * (1 << 10)))",
         'self.dfa_size_limit.unwrap_or(Some(if cfg!(any(target_os = "minik", feature = "minik-memory-test")) { 32 * 1024 } else { 40 * (1 << 10) }))'),
        ("self.hybrid.unwrap_or(true)",
         'self.hybrid.unwrap_or(!cfg!(any(target_os = "minik", feature = "minik-memory-test")))'),
        ("self.dfa.unwrap_or(true)",
         'self.dfa.unwrap_or(!cfg!(any(target_os = "minik", feature = "minik-memory-test")))'),
    ):
        if meta_text.count(old) != 1:
            raise ValueError("pinned regex optional-engine budget seam changed")
        meta_text = meta_text.replace(old, new)
    regex_meta.write_text(meta_text)
    regex_manifest = regex_dependency / "Cargo.toml"
    regex_manifest.write_text(regex_manifest.read_text().replace(
        "[features]\n", "[features]\nminik-memory-test = []\n", 1))
    root_manifest.write_text(root_manifest.read_text().replace(
        "[patch.crates-io]", '[patch.crates-io]\nregex-automata = { path = "minik-dependencies/regex-automata" }', 1)
        + '\n[dev-dependencies.regex-automata]\n'
        + f'version = "={regex_package["version"]}"\nfeatures = ["minik-memory-test"]\n')
    interprocess_checksum = stage_interprocess(ROOT, stage, args.crossterm, lock)
    portable = stage / "vendor/portable-pty"
    portable_manifest = portable / "Cargo.toml"
    portable_text = portable_manifest.read_text()
    for name in ("filedescriptor", "libc", "nix", "serial2"):
        old = f"[dependencies.{name}]"
        if portable_text.count(old) != 1:
            raise ValueError(f"pinned portable-pty dependency seam changed: {name}")
        portable_text = portable_text.replace(old, f'[target."cfg(any(unix, windows))".dependencies.{name}]')
    portable_manifest.write_text(portable_text + '\n[target.\'cfg(target_os = "minik")\'.dependencies]\n'
                                 f'minik-abi = {{ path = "{ROOT / "abi"}" }}\n')
    portable_lib = portable / "src/lib.rs"
    text = portable_lib.read_text().replace("pub mod serial;", "#[cfg(any(unix, windows))]\npub mod serial;", 1)
    text = text.replace("    #[cfg(unix)]\n    fn clone_killer(&self)", '''
    #[cfg(target_os = "minik")]
    fn clone_killer(&self) -> Box<dyn ChildKiller + Send + Sync> {
        Box::new(ProcessSignaller { pid: self.process_id() })
    }

    #[cfg(unix)]
    fn clone_killer(&self)''', 1)
    text += '''
#[cfg(target_os = "minik")]
mod minik;
#[cfg(target_os = "minik")]
pub type NativePtySystem = minik::MinikPtySystem;
#[cfg(target_os = "minik")]
impl ChildKiller for ProcessSignaller {
    fn kill(&mut self) -> IoResult<()> {
        match self.pid { Some(pid) => minik::signal_child(pid), None => Ok(()) }
    }
    fn clone_killer(&self) -> Box<dyn ChildKiller + Send + Sync> {
        Box::new(Self { pid: self.pid })
    }
}
'''
    portable_lib.write_text(text + '''
#[cfg(target_os = "minik")]
pub fn minik_foreground_group(pid: u32) -> std::io::Result<Option<u32>> {
    minik::foreground_group(pid)
}
''')
    shutil.copyfile(ROOT / "ports/herdr-native/portable_pty.rs", portable / "src/minik.rs")
    shutil.copyfile(ROOT / "ports/herdr-native/native.rs", portable / "src/minik-native.rs")
    builder = portable / "src/cmdbuilder.rs"
    builder.write_text(builder.read_text() + '''
#[cfg(target_os = "minik")]
impl CommandBuilder {
    pub(crate) fn minik_environment(&self) -> anyhow::Result<Vec<(String, String)>> {
        self.envs.values().map(|entry| {
            let key = entry.preferred_key.to_str().ok_or_else(|| anyhow::anyhow!("Minik environment key requires UTF-8"))?;
            let value = entry.value.to_str().ok_or_else(|| anyhow::anyhow!("Minik environment value requires UTF-8"))?;
            Ok((key.to_owned(), value.to_owned()))
        }).collect()
    }
}
''')
    stage_platform(ROOT, stage)
    build = stage / "crates/ghostty-vt/build.rs"
    build_text = build.read_text()
    seam = '        "x86_64-unknown-linux-gnu" => "x86_64-linux-gnu",'
    scalar_seam = 'let simd = env_bool("LIBGHOSTTY_VT_SIMD").unwrap_or(true);'
    if build_text.count(seam) != 1 or build_text.count(scalar_seam) != 1:
        raise ValueError("pinned Ghostty build target seam changed")
    build.write_text(build_text.replace(seam,
        '        "x86_64-minik" => "x86_64-freestanding-none",\n' + seam).replace(
        scalar_seam,
        'let simd = env_bool("LIBGHOSTTY_VT_SIMD")\n'
        '        .unwrap_or_else(|| env::var("TARGET").as_deref() != Ok("x86_64-minik"));', 1))
    probe = stage / "minik-probe"
    from herdr_tui_ghostty_stage import stage_ghostty
    stage_ghostty(ROOT, stage)
    probe.mkdir()
    shutil.copyfile(stage / "Cargo.lock", probe / "Cargo.lock")
    (probe / "Cargo.toml").write_text(
        '[package]\nname = "minik-crossterm-probe"\nversion = "0.1.0"\nedition = "2024"\n'
        '[workspace]\n[[bin]]\nname = "crossterm-probe"\n'
        f'path = "{ROOT / "ports/herdr-native/crossterm_probe.rs"}"\n'
        '[[bin]]\nname = "portable-probe"\n'
        f'path = "{ROOT / "ports/herdr-native/portable_probe.rs"}"\n'
        '[[bin]]\nname = "interprocess-probe"\n'
        f'path = "{ROOT / "ports/herdr-native/interprocess_probe.rs"}"\n'
        '[[bin]]\nname = "tui-bridge-probe"\n'
        f'path = "{ROOT / "ports/herdr-native/tui_bridge_probe.rs"}"\n'
        '[[bin]]\nname = "tui-ghostty-probe"\n'
        f'path = "{ROOT / "ports/herdr-native/tui_ghostty_probe.rs"}"\n'
        '[[bin]]\nname = "tui-terminal"\n'
        f'path = "{ROOT / "ports/herdr-native/tui_terminal.rs"}"\n'
        '[[bin]]\nname = "private-profile-probe"\n'
        f'path = "{ROOT / "ports/herdr-native/private_profile_probe.rs"}"\n'
        '[dependencies]\ncrossterm = { path = "../minik-dependencies/crossterm" }\n'
        'portable-pty = { path = "../vendor/portable-pty" }\n'
        'interprocess = { path = "../minik-dependencies/interprocess" }\n'
        'ctrlc = { path = "../minik-dependencies/ctrlc", features = ["termination"] }\n'
        'sha2 = "0.10"\ntracing = "0.1.44"\n'
        'ghostty-vt = { path = "../crates/ghostty-vt" }\n'
        f'minik-abi = {{ path = "{ROOT / "abi"}" }}\n'
        '[profile.release]\npanic = "abort"\nopt-level = "s"\ncodegen-units = 1\n')
    print(f"TUI={PIN} crossterm_manifest_sha256={hashlib.sha256(original_manifest.encode()).hexdigest()} "
          f"stage={stage}")
    identity = {
        "tui": PIN, "crossterm": package["checksum"],
        "interprocess": interprocess_checksum,
        "ghostty": json.loads((stage / "vendor/libghostty-vt.vendor.json").read_text())["source_commit"],
        "backend_sha256": hashlib.sha256(backend.encode()).hexdigest(),
        "portable_backend_sha256": hashlib.sha256((ROOT / "ports/herdr-native/portable_pty.rs").read_bytes()).hexdigest(),
        "interprocess_backend_sha256": hashlib.sha256((ROOT / "ports/herdr-native/interprocess.rs").read_bytes()).hexdigest(),
        "ctrlc_backend_sha256": hashlib.sha256((ROOT / "ports/herdr-native/ctrlc.rs").read_bytes()).hexdigest(),
        "regex_automata_archive_sha256": regex_package["checksum"],
        "regex_automata_version": regex_package["version"],
        "regex_automata_compiler_sha256": hashlib.sha256(regex_compiler.read_bytes()).hexdigest(),
        "regex_automata_builder_sha256": hashlib.sha256(regex_builder.read_bytes()).hexdigest(),
        "regex_automata_nfa_sha256": hashlib.sha256(regex_nfa.read_bytes()).hexdigest(),
        "regex_automata_meta_sha256": hashlib.sha256(regex_meta.read_bytes()).hexdigest(),
        "native_regex_utf8_cache_entries": 1024,
        "native_regex_optional_engine_bytes": 32 * 1024,
        "native_regex_reverse_dfa_default": False,
        "link_inputs_sha256": {
            str(args.runtime_library.resolve().relative_to(ROOT)):
                hashlib.sha256(args.runtime_library.read_bytes()).hexdigest(),
        },
        "scope": "original TUI with native platform bridges and genuine Ghostty clock/waits; runtime usability is not established by staging",
    }
    inputs = ["tools/prepare-herdr-tui.py", "tools/herdr_tui_platform_stage.py",
              "tools/herdr_tui_ghostty_stage.py", "tools/herdr_interprocess_stage.py",
              "ports/herdr-native/tui_platform.rs", "ports/herdr-native/tui_process.rs",
              "ports/herdr-native/ghostty_io.rs", "ports/herdr-native/ghostty_tiny_io.zig",
              "ports/herdr-native/ghostty_allocator.rs",
              "ports/herdr-native/native.rs", "ports/herdr-native/files.rs",
              "ports/herdr-native/async_process.rs", "ports/herdr-native/observation.rs",
              "ports/herdr-native/reactor.rs", "ports/herdr-native/crossterm.rs",
              "ports/herdr-native/portable_pty.rs", "ports/herdr-native/interprocess.rs",
              "ports/herdr-native/ctrlc.rs"]
    inputs.extend(["ports/herdr-native/tui_terminal.rs", "ports/rust-std/prepare.py",
                   "ports/rust-std/src/process.rs", "ports/rust-std/src/alloc.rs",
                   "user/c/memory.c"])
    inputs.extend(["abi/Cargo.toml", "ports/rust-std/x86_64-minik.json",
                   "ports/rust-std/allocator.mk", "user/linker.ld"])
    for directory, pattern in (("abi/src", "*.rs"), ("ports/rust-std/src", "*.rs"),
                               ("user/c/include", "*.h")):
        inputs.extend(str(path.relative_to(ROOT))
                      for path in sorted((ROOT / directory).rglob(pattern)))
    identity["source_inputs_sha256"] = {path: hashlib.sha256((ROOT / path).read_bytes()).hexdigest()
                                       for path in sorted(set(inputs))}
    (stage / ".minik-tui-stage.json").write_text(json.dumps(identity, indent=2) + "\n")


if __name__ == "__main__":
    main()
