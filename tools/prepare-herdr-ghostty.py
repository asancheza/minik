#!/usr/bin/env python3
"""Stage the pinned original Ghostty binding with explicit Minik adaptations."""
import argparse
import hashlib
from pathlib import Path
import shutil
import subprocess

ROOT = Path(__file__).resolve().parent.parent
CORE = "b7a5ad18f4c96ed49d1242d7aa43dc07abfde70e"
GHOSTTY = "1e5cdb865807abc990181efb8ebfa9122955cce2"


def replace(text, old, new):
    if text.count(old) != 1:
        raise RuntimeError(f"pinned Ghostty source seam changed: {old}")
    return text.replace(old, new)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", type=Path, required=True)
    parser.add_argument("--sections", action="store_true",
                        help="use native-only function/data sections for genuine dead-code elimination")
    args = parser.parse_args()
    source = args.source.resolve()
    for directory, revision in [(source, CORE), (source / "vendor/ghostty", GHOSTTY)]:
        actual = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=directory, text=True).strip()
        if actual != revision:
            raise RuntimeError(f"source revision mismatch: {directory}: {actual}")
    subprocess.run(["git", "diff", "--exit-code", "--", "crates/ghostty-vt"], cwd=source, check=True)
    subprocess.run(["git", "diff", "--cached", "--exit-code", "--", "crates/ghostty-vt"], cwd=source, check=True)
    for arguments in [["diff", "--exit-code"], ["diff", "--cached", "--exit-code"]]:
        subprocess.run(["git", *arguments], cwd=source / "vendor/ghostty", check=True)
    stage = ROOT / ("build/herdr-ghostty-sections-source" if args.sections else "build/herdr-ghostty-source")
    marker = stage / ".minik-ghostty-stage"
    if stage.exists() and (not marker.is_file() or marker.read_text() != CORE):
        raise RuntimeError(f"refusing to overwrite unowned staging directory: {stage}")
    crate = stage / "crates/ghostty-vt"
    (crate / "src").mkdir(parents=True, exist_ok=True)
    marker.write_text(CORE)
    vendor = stage / "vendor"
    vendor.mkdir(exist_ok=True)
    link = vendor / "ghostty"
    if args.sections:
        if link.exists() or link.is_symlink():
            raise FileExistsError("refusing to overwrite a native Ghostty section experiment")
        original_vendor = source / "vendor/ghostty"
        link.mkdir()
        for path in original_vendor.iterdir():
            if path.name in {".git", ".zig-cache", "zig-out", "src"}:
                continue
            if path.name == "build.zig":
                shutil.copyfile(path, link / path.name)
            else:
                (link / path.name).symlink_to(path, target_is_directory=path.is_dir())
        (link / "src").mkdir()
        for path in (original_vendor / "src").iterdir():
            if path.name == "build":
                shutil.copytree(path, link / "src/build")
            else:
                (link / "src" / path.name).symlink_to(path, target_is_directory=path.is_dir())
        lib = link / "src/build/GhosttyLibVt.zig"
        lib.write_text(replace(
            lib.read_text(),
            '    lib.installHeadersDirectory(',
            '    if (target.result.os.tag == .freestanding) {\n'
            '        lib.link_function_sections = true;\n'
            '        lib.link_data_sections = true;\n'
            '    }\n    lib.installHeadersDirectory(',
        ))
    else:
        if link.is_symlink() and link.resolve() != source / "vendor/ghostty":
            raise RuntimeError("staged Ghostty source link points at another checkout")
        if not link.exists():
            link.symlink_to(source / "vendor/ghostty", target_is_directory=True)
    original = source / "crates/ghostty-vt"
    text = (original / "src/lib.rs").read_text()
    for function in ["terminal_new", "key_encoder_new", "key_event_new", "mouse_encoder_new",
                     "mouse_event_new", "formatter_terminal_new", "snapshot_decoder_new_buf"]:
        text = replace(text, f"ffi::ghostty_{function}(ptr::null(),",
                       f"ffi::ghostty_{function}(allocator(),")
    for function, first in [("terminal_continuation_alloc", "self.raw"),
                            ("formatter_format_alloc", "f"), ("snapshot_encode_alloc", "self.raw")]:
        text = replace(text, f"ffi::ghostty_{function}({first}, ptr::null(),",
                       f"ffi::ghostty_{function}({first}, allocator(),")
    text = replace(text, "ffi::ghostty_free(ptr::null::<c_void>(),", "ffi::ghostty_free(allocator(),")
    text += """

#[cfg(target_os = "minik")]
mod minik_allocator;

fn allocator() -> *const c_void {
    #[cfg(target_os = "minik")]
    { minik_allocator::get() }
    #[cfg(not(target_os = "minik"))]
    { ptr::null() }
}
"""
    (crate / "src/lib.rs").write_text(text)
    shutil.copyfile(ROOT / "ports/herdr-native/ghostty_allocator.rs", crate / "src/minik_allocator.rs")
    build = (original / "build.rs").read_text()
    build = replace(build, '    } else {\n        "linux"\n    };',
                    '    } else if triple.contains("minik") {\n        "freestanding"\n    } else {\n        "linux"\n    };')
    build = replace(build, '"-Doptimize=ReleaseFast"',
                    'if target.contains("minik") { "-Doptimize=ReleaseSmall" } else { "-Doptimize=ReleaseFast" }')
    (crate / "build.rs").write_text(build)
    (crate / "Cargo.toml").write_text(
        '[package]\nname = "ghostty-vt"\nversion = "0.0.0"\nedition = "2024"\n'
        'license = "Apache-2.0"\nlinks = "ghostty-vt"\n'
        '[features]\nallocator-probe = []\n'
        '[target.\'cfg(target_os = "minik")\'.dependencies]\n'
        'minik-abi = { path = "../../../../abi" }\n[workspace]\n')
    shutil.copyfile(source / "LICENSE", crate / "LICENSE")
    shutil.copyfile(source / "vendor/ghostty/LICENSE", stage / "GHOSTTY-LICENSE")
    print(f"core={CORE} ghostty={GHOSTTY} original_binding_sha256="
          f"{hashlib.sha256((original / 'src/lib.rs').read_bytes()).hexdigest()} stage={stage}")


if __name__ == "__main__":
    main()
