#!/usr/bin/env python3
"""Cross-link the pinned original core with the genuine Minik runtime."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tomllib
from stage_user import load_image

ROOT = Path(__file__).resolve().parent.parent
CORE = "b7a5ad18f4c96ed49d1242d7aa43dc07abfde70e"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--stage", type=Path, required=True)
    parser.add_argument("--target-dir", type=Path,
                        help="separate build output to preserve frozen artifacts")
    parser.add_argument("--runtime-dir", type=Path,
                        help="separate native sysroot and allocator for the selected backend")
    args = parser.parse_args()
    stage = args.stage.resolve()
    if not stage.is_relative_to(ROOT / "build"):
        raise ValueError("native core stage must remain in this worktree's build directory")
    identity = json.loads((stage / ".minik-core-stage.json").read_text())
    if identity["core"] != CORE or not identity["native_platform_exports"]:
        raise RuntimeError("build needs the pinned original native core stage")
    runtime = (args.runtime_dir or ROOT / "build/herdr-local-native").resolve()
    if not runtime.is_relative_to(ROOT / "build"):
        raise ValueError("native runtime must remain in this worktree's build directory")
    for path in [runtime / "rustc-minik", runtime / "libminikalloc.a"]:
        if not path.is_file():
            raise FileNotFoundError(f"first build the local native runtime: {path}")
    target = (args.target_dir or ROOT / "build/herdr-core-native-mvp-target").resolve()
    if not target.is_relative_to(ROOT / "build"):
        raise ValueError("native build output must remain in this worktree's build directory")
    target.mkdir(parents=True, exist_ok=True)
    env = os.environ.copy()
    env.pop("RUSTFLAGS", None)
    env["RUSTC"] = str(runtime / "rustc-minik")
    env["CARGO_TARGET_DIR"] = str(target)
    env["PATH"] = str(ROOT / "build/toolchains/zig-aarch64-macos-0.16.0") + os.pathsep + env["PATH"]
    env["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join([
        "-L", f"native={runtime}", "-l", "static=minikalloc",
        "-C", f"link-arg=-T{ROOT / 'user/linker.ld'}",
        "-C", f"link-arg=-Map={target / 'herdr-core.map'}",
        "--cfg", 'getrandom_backend="custom"',
    ])
    env.update(CARGO_PROFILE_RELEASE_OPT_LEVEL="z", CARGO_PROFILE_RELEASE_LTO="fat",
               CARGO_PROFILE_RELEASE_CODEGEN_UNITS="1", CARGO_PROFILE_RELEASE_STRIP="symbols")
    subprocess.run([
        "cargo", "+nightly", "build", "--offline", "--no-default-features",
        "--features", "minik-local", "--bin", "herdr-core", "--release",
        "-Z", "json-target-spec", "-Z", "build-std=std,panic_abort",
        "-Z", "build-std-features=compiler-builtins-mem",
        "--manifest-path", str(stage / "crates/herdr-core/Cargo.toml"),
        "--target", str(ROOT / "ports/rust-std/x86_64-minik.json"),
    ], cwd=ROOT, env=env, check=True)
    elf = target / "x86_64-minik/release/herdr-core"
    image = elf.read_bytes()
    entry, segments = load_image(image)
    pages = {page for address, _, _, size, _, _, _ in segments
             for page in range(address // 4096, (address + size + 4095) // 4096)}
    notices = target / "hc.notices"
    shutil.copyfile(stage / "crates/herdr-core/THIRD-PARTY-NOTICES", notices)
    source = hashlib.sha256()
    for path in sorted((stage / "crates/herdr-core/src").rglob("*")):
        if path.is_file():
            source.update(str(path.relative_to(stage)).encode() + b"\0" + path.read_bytes())
    manifest = stage / "crates/herdr-core/Cargo.toml"
    ghostty = Path(tomllib.loads(manifest.read_text())["dependencies"]["ghostty-vt"]["path"])
    plan = json.loads(subprocess.check_output(
        ["python3", str(ROOT / "tools/test-elf.py"), "--image", str(elf)],
        cwd=ROOT, text=True))
    static_fit = (len(image) <= plan["file_limit_bytes"]
                  and plan["required_with_heap_pages"] <= plan["quota"])
    result = {"core": CORE, "native_sources_sha256": source.hexdigest(),
              "ghostty": "1e5cdb865807abc990181efb8ebfa9122955cce2",
              "ghostty_binding_sha256": hashlib.sha256((ghostty / "src/lib.rs").read_bytes()).hexdigest(),
              "ghostty_build_sha256": hashlib.sha256((ghostty / "build.rs").read_bytes()).hexdigest(),
              "ghostty_library_build_sha256": hashlib.sha256(
                  (ghostty / "../../vendor/ghostty/src/build/GhosttyLibVt.zig").read_bytes()).hexdigest(),
              "elf": str(elf), "elf_sha256": hashlib.sha256(image).hexdigest(),
              "elf_bytes": len(image), "entry": entry, "mapped_elf_pages": len(pages),
              "minimum_elf_and_stack_pages": len(pages) + 16,
              "elf_limit_bytes": plan["file_limit_bytes"], "default_owned_page_budget": 512,
              "load_profile": "large-native", "selected_owned_page_budget": plan["quota"],
              "required_image_pages": plan["required_image_pages"],
              "required_with_heap_pages": plan["required_with_heap_pages"],
              "kernel_planner_sha256": hashlib.sha256(
                  (ROOT / "kernel/src/elf.rs").read_bytes()).hexdigest(),
              "fits_static_guest_limits": static_fit, "runtime_peak_heap_pages": None,
              "notices": str(notices), "notices_sha256": hashlib.sha256(notices.read_bytes()).hexdigest(),
              "status": ("linked; requires authorized pre-load large-native; execution not verified"
                         if static_fit else "linked; blocked by selected profile limits")}
    (target / "identity.json").write_text(json.dumps(result, indent=2) + "\n")
    print(json.dumps(result))


if __name__ == "__main__":
    main()
