#!/usr/bin/env python3
"""Build a private CLI proof ISO with only the cached kernel/user dependencies."""
import argparse
from pathlib import Path
import re
import shutil
import subprocess

ROOT = Path(__file__).resolve().parent.parent


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--prepare-only", action="store_true")
    parser.add_argument("--snapshot", type=Path,
                        help="separate private source snapshot to preserve frozen proof images")
    args = parser.parse_args()
    snapshot = (args.snapshot or ROOT / "build/runtime-source").resolve()
    if not snapshot.is_relative_to(ROOT / "build"):
        raise ValueError("private runtime source must remain in this worktree's build directory")
    snapshot.mkdir(parents=True, exist_ok=True)
    for path in ("abi", "kernel", "user", "apps", "tools", "boot", "packages/json", "packages/pkg"):
        shutil.copytree(ROOT / path, snapshot / path, dirs_exist_ok=True,
                        ignore=shutil.ignore_patterns("__pycache__"))
    for path in ("Makefile", "Cargo.lock"):
        shutil.copy2(ROOT / path, snapshot / path)
    allocator = Path("ports/rust-std/allocator.mk")
    (snapshot / allocator).parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(ROOT / allocator, snapshot / allocator)
    manifest = (ROOT / "Cargo.toml").read_text()
    manifest, changed = re.subn(
        r"(?m)^members = \[.*\]$",
        'members = ["abi", "kernel", "user", "packages/json", "packages/pkg"]',
        manifest, count=1)
    if changed != 1:
        raise ValueError("unrecognized root workspace member declaration")
    # Keep every selected crate manifest and dependency unchanged. Only exclude
    # unrelated PDF/preview applications from offline workspace resolution.
    (snapshot / "Cargo.toml").write_text(manifest)
    (snapshot / "boot/limine.conf").write_text(
        "timeout: 0\nserial: yes\n\n/Minik private runtime proof\n"
        "    protocol: limine\n    path: boot():/boot/minik\n"
        "    kaslr: no\n    cmdline: minik.boot=cli\n")
    if not args.prepare_only:
        subprocess.run([
            "make", "-j2", "image", "ISO=build/large-runtime.iso",
            "ISO_ROOT=build/large-runtime-iso",
            "EMBEDDED_USER_DIR=target/x86_64-unknown-none/release/large-runtime-embedded",
            f"MICROPYTHON_BUILD={snapshot / 'build/large-runtime-micropython'}",
        ], cwd=snapshot, check=True)
    print(f"Private source snapshot: {snapshot}")


if __name__ == "__main__":
    main()
