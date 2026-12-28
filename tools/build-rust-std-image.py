#!/usr/bin/env python3
"""Build a private Minik std/Tokio test ISO, without altering kernel sources."""
import argparse
import hashlib
import json
import os
import shutil
import subprocess
import tomllib
from stage_user import ROOT, verify


def run(command, **kwargs):
    subprocess.run(command, cwd=ROOT, check=True, **kwargs)


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", default="minik-storage-dev",
                        help="already installed native build/QEMU image; never pulled")
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--ghostty", action="store_true",
                        help="build the separately staged original Ghostty VT probe")
    group.add_argument("--local", action="store_true",
                       help="build the separate native local filesystem/process unit")
    group.add_argument("--std-regression", action="store_true",
                       help="build the original runtime probe separately against the new local PAL")
    args = parser.parse_args()
    kind = ("herdr-std-regression" if args.std_regression else "herdr-local" if args.local
            else "herdr-ghostty" if args.ghostty else "rust-std")
    manifest = ROOT / ("ports/herdr-native/local-probe/Cargo.toml" if args.local
                       else "ports/herdr-native/ghostty-probe/Cargo.toml" if args.ghostty
                       else "ports/rust-std/probe/Cargo.toml")
    binary = "minik-herdr-local-probe" if args.local else "minik-ghostty-probe" if args.ghostty else "minik-std-probe"
    iso = f"build/{kind}.iso"
    iso_root = f"build/{kind}-iso"
    embedded_name = f"build/{kind}-embedded"
    vendor = ROOT / "build/herdr-kernel-vendor"
    config = subprocess.check_output(
        ["cargo", "+nightly", "vendor", "--locked", "--offline",
         "--versioned-dirs", str(vendor)], cwd=ROOT, text=True)
    if tomllib.loads(config)["source"]["vendored-sources"]["directory"] != str(vendor):
        raise RuntimeError("Cargo returned an unexpected kernel vendor directory")
    cargo_home = ROOT / "build/herdr-kernel-cargo"
    cargo_home.mkdir(parents=True, exist_ok=True)
    (cargo_home / "config.toml").write_text(
        config.replace(str(vendor), "/work/" + str(vendor.relative_to(ROOT))))
    docker = ["docker", "run", "--rm", "--pull=never", "--network", "none",
              "-v", f"{ROOT}:/work", "-w", "/work", args.image,
              "env", "CARGO_HOME=/work/build/herdr-kernel-cargo"]
    base_target = ROOT / f"build/{kind}-native/base-target"
    out = base_target / "x86_64-unknown-none/release"
    docker_target = "/work/" + str(base_target.relative_to(ROOT))
    run(docker + ["env", f"CARGO_TARGET_DIR={docker_target}", "make", "image",
                  f"OUT={out.relative_to(ROOT)}",
                  f"ISO={iso}", f"ISO_ROOT={iso_root}"])
    run(docker + ["make", "rust-std-allocator"])
    separate = args.local or args.std_regression
    sysroot = ROOT / (f"build/{kind}-native/sysroot" if separate else "build/rust-std-native/sysroot")
    prepare = ["python3", str(ROOT / "ports/rust-std/prepare.py"), "--sysroot", str(sysroot)]
    if separate:
        prepare += ["--local-io"]
        shutil.copyfile(ROOT / "build/rust-std-native/libminikalloc.a",
                        sysroot.parent / "libminikalloc.a")
    run(prepare)
    env = os.environ.copy()
    env["RUSTC"] = str(sysroot.parent / "rustc-minik")
    env["CARGO_TARGET_DIR"] = str(manifest.parent / "target")
    # Cargo's string-valued flags cannot represent these paths portably.
    env.pop("RUSTFLAGS", None)
    flags = [
        "-L", f"native={sysroot.parent}", "-l", "static=minikalloc",
        "-C", f"link-arg=-T{ROOT / 'user/linker.ld'}"]
    if args.local:
        flags += ["--cfg", 'getrandom_backend="custom"']
    if args.ghostty:
        zig = ROOT / "build/toolchains/zig-aarch64-macos-0.16.0/zig"
        if subprocess.check_output([str(zig), "version"], text=True).strip() != "0.16.0":
            raise RuntimeError("Ghostty requires the pinned Zig 0.16.0 compiler")
        env["PATH"] = str(zig.parent) + os.pathsep + env.get("PATH", "")
        run(docker + ["make", "rust-std-strings"])
        flags += ["-l", "static=minikstrings"]
    env["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(flags)
    run(["cargo", "+nightly", "build", "--locked", "-Z", "json-target-spec",
         "-Z", "build-std=std,panic_abort", "-Z", "build-std-features=compiler-builtins-mem",
         "--manifest-path", str(manifest),
         "--release", "--target", str(ROOT / "ports/rust-std/x86_64-minik.json")], env=env)
    elf = manifest.parent / f"target/x86_64-minik/release/{binary}"
    embedded = ROOT / embedded_name
    shutil.copytree(out / "embedded", embedded, dirs_exist_ok=True)
    run(docker + ["x86_64-linux-gnu-objcopy", "--strip-all",
                  "/work/" + str(elf.relative_to(ROOT)), f"/work/{embedded_name}/probe"])
    verify(elf.read_bytes(), (embedded / "probe").read_bytes())
    kernel_flags = ("-C link-arg=-Tkernel/linker.ld -C relocation-model=static "
                    "-C code-model=kernel -C no-redzone=yes")
    run(docker + ["env", f"CARGO_TARGET_DIR={docker_target}",
                  f"MINIK_USER_DIR=/work/{embedded_name}",
                  f"CARGO_TARGET_X86_64_UNKNOWN_NONE_RUSTFLAGS={kernel_flags}",
                  "cargo", "build", "--offline", "--release", "--target",
                  "x86_64-unknown-none", "-p", "minik-kernel"])
    shutil.copyfile(out / "minik-kernel",
                    ROOT / f"{iso_root}/boot/minik")
    run(docker + ["xorriso", "-as", "mkisofs", "-quiet", "-b",
                  "boot/limine/limine-bios-cd.bin", "-no-emul-boot",
                  "-boot-load-size", "4", "-boot-info-table", "--efi-boot",
                  "boot/limine/limine-uefi-cd.bin", "-efi-boot-part", "--efi-boot-image",
                  "--protective-msdos-label", iso_root, "-o", iso])
    run(docker + ["/opt/limine/limine", "bios-install", iso])
    base = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip()
    identity = {"source_head": base, "rust_commit": "9431e4e320dee2ca9b1ddc393113a8d41d673ad5",
                "image": args.image,
                "probe": binary,
                "kernel_sha256": digest(ROOT / f"{iso_root}/boot/minik"),
                "iso_sha256": digest(ROOT / iso),
                "elf_sha256": digest(embedded / "probe")}
    identity["owned_page_budget"] = 512
    identity["kernel_cargo_lock_sha256"] = digest(ROOT / "Cargo.lock")
    identity["workspace_patch_sha256"] = hashlib.sha256(subprocess.check_output(
        ["git", "diff", "--binary", "HEAD"], cwd=ROOT)).hexdigest()
    identity["thread_stack_bytes"] = 65536
    if not args.ghostty and not args.local:
        identity["tokio"] = "1.54.1"
    if args.ghostty:
        identity["herdr_core"] = "b7a5ad18f4c96ed49d1242d7aa43dc07abfde70e"
        identity["ghostty"] = "1e5cdb865807abc990181efb8ebfa9122955cce2"
        identity["zig_sha256"] = digest(zig)
        binding = ROOT / "build/herdr-ghostty-source/crates/ghostty-vt"
        identity["ghostty_binding_sha256"] = digest(binding / "src/lib.rs")
        identity["ghostty_build_sha256"] = digest(binding / "build.rs")
        identity["ghostty_optimize"] = "ReleaseSmall"
        identity["staging_tool_sha256"] = digest(ROOT / "tools/prepare-herdr-ghostty.py")
    source = hashlib.sha256()
    for path in sorted((ROOT / "ports/rust-std").rglob("*")):
        if path.is_file() and "target" not in path.parts and "__pycache__" not in path.parts:
            source.update(str(path.relative_to(ROOT)).encode() + b"\0" + path.read_bytes())
    source.update((ROOT / "user/c/memory.c").read_bytes())
    if args.ghostty:
        source.update((ROOT / "user/c/libc.c").read_bytes())
    for path in sorted((ROOT / "ports/herdr-native").rglob("*")):
        if path.is_file() and "target" not in path.parts and "__pycache__" not in path.parts:
            source.update(str(path.relative_to(ROOT)).encode() + b"\0" + path.read_bytes())
    identity["runtime_sources_sha256"] = source.hexdigest()
    (ROOT / f"build/{kind}-native/identity.json").write_text(json.dumps(identity, indent=2) + "\n")
    print(json.dumps(identity))


if __name__ == "__main__":
    main()
