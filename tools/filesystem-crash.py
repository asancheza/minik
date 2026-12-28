#!/usr/bin/env python3
"""Kill real QEMU at durable write phases, reboot and verify exact v4 rollback."""
import os
import argparse
from pathlib import Path
import runpy
import shutil
import struct
import subprocess
import sys
import tempfile

sys.dont_write_bytecode = True
from smoke import Minik, ROOT, contains

format_tools = runpy.run_path(str(ROOT / "tools/upgrade-image.py"))
checksum = format_tools["checksum"]
upgrade = format_tools["upgrade"]
validate = format_tools["validate_image"]
MAIN_BYTES = format_tools["LARGE_BYTES"]
META_BYTES = format_tools["METADATA"]

METADATA_PHASES = (
    "undo-metadata-write", "undo-metadata", "undo-data", "undo-flushed",
    "undo-published", "main-dirty", "main-metadata-write",
    "main-metadata-flushed", "main-clean-write", "main-clean-flushed", "undo-cleared",
)
DATA_PHASES = (*METADATA_PHASES, "undo-data-write", "data-dirty", "main-data-write", "main-data")
RECOVERY_PHASES = ("recovery-data-write", "recovery-data", "recovery-metadata-write", "recovery-metadata", "recovery-header")
OPERATIONS = {
    "create": ("touch /data/created", METADATA_PHASES),
    "unlink": ("probe fs-unlink", METADATA_PHASES),
    "rename": ("probe fs-rename", METADATA_PHASES),
    "rename-no-replace": ("probe fs-rename-no-replace", METADATA_PHASES),
    "chmod": ("control chmod 600 /data/old", METADATA_PHASES),
    "replace": ("write /data/old replacement-text", DATA_PHASES),
    "overwrite": ("python -c f=open('/data/old','r+'); f.seek(5); f.write('overwrite'); f.close()", DATA_PHASES),
    "gap": ("python -c f=open('/data/old','r+'); f.seek(1536); f.write('gap'); f.close()", DATA_PHASES),
}


def private_build():
    return [
        "OUT=build/v4-proof-target/x86_64-unknown-none/release",
        "EMBEDDED_USER_DIR=build/v4-proof-embedded",
        "MICROPYTHON_BUILD=/work/build/v4-proof-micropython",
    ]


def build_iso(directory, phase, private=False):
    iso = directory / f"{phase}.iso"
    env = dict(os.environ, MINIK_FS_CRASH_PHASE=phase)
    if private:
        env.update(CARGO_TARGET_DIR="/work/build/v4-proof-target", CARGO_BUILD_JOBS="2")
    log_path = directory / f"{phase}-build.log"
    try:
        with log_path.open("wb") as log:
            subprocess.run(["make", "-j2", "image", f"ISO={iso}", f"ISO_ROOT={directory / 'iso-root'}",
                            *(private_build() if private else [])],
                           cwd=ROOT, env=env, stdout=log, stderr=subprocess.STDOUT, check=True)
    except subprocess.CalledProcessError:
        sys.stderr.write(f"Filesystem crash ISO build failed ({phase}); {log_path}:\n")
        sys.stderr.write(log_path.read_text(errors="replace"))
        raise
    return iso


def log_guest(directory, label, guest):
    (directory / f"{label}.log").write_bytes(guest.transcript)


def kill_at(directory, label, disk, iso, phase, command=None):
    guest = Minik(network=False, disk=disk, iso=iso)
    try:
        if command:
            contains(guest.until("minik> "), "/data mounted")
            guest.process.stdin.write(command.encode() + b"\r")
            guest.process.stdin.flush()
        guest.until(f"minikfs: crash checkpoint {phase}")
        # SIGKILL: do not run QEMU's normal exit/disk-flush path.
        guest.process.kill()
        guest.process.wait(timeout=5)
    except Exception:
        sys.stderr.write(guest.transcript.decode(errors="replace"))
        raise
    finally:
        guest.close()
        log_guest(directory, label, guest)


def reboot(directory, label, disk, iso, mounted=True):
    guest = Minik(network=False, disk=disk, iso=iso)
    try:
        startup = guest.until("minik> ")
        contains(startup, "/data mounted (v4" if mounted else "/data unavailable")
        if mounted:
            contains(guest.command("probe fs-ram"), "filesystem rename/unlink/cwd/leases/resources OK")
        guest.halt()
    finally:
        guest.close()
        log_guest(directory, label, guest)
    return disk.read_bytes()


def seed(directory):
    source = directory / "v1.img"
    image = bytearray(format_tools["BYTES"])
    image[:8] = b"MINIKFS\0"
    struct.pack_into("<6I", image, 8, 1, 512, len(image) // 512, 32, 4096, 1)
    struct.pack_into("<Q", image, 32, 7)
    image[512] = 2
    struct.pack_into("<Q", image, 40, checksum(image[512:]))
    source.write_bytes(image)
    old, new = directory / "old.txt", directory / "new.txt"
    old.write_bytes(b"O" * 1300)
    new.write_bytes(b"destination")
    additions = [f"/data/old={old}", f"/data/new={new}"]
    v4, v3 = directory / "v4.img", directory / "v3.img"
    upgrade(source, v4, 4, additions)
    upgrade(source, v3, 3, additions)
    assert source.read_bytes() == image, "migration changed source"
    try:
        upgrade(source, v4, 4)
        raise AssertionError("migration overwrote output")
    except FileExistsError:
        pass
    return v4, v3


def negative_controls(directory, recovery_seed, normal, data_undo=True):
    disk = directory / "negative.img"
    for label in ("bad-control", "bad-bounds", "bad-undo-metadata", "bad-undo-data", "readonly-undo"):
        if label == "bad-undo-data" and not data_undo:
            continue
        shutil.copyfile(recovery_seed, disk)
        with disk.open("r+b") as image:
            if label == "bad-control":
                image.seek(MAIN_BYTES + 32)
                image.write(b"\xff" * 8)
            elif label == "bad-bounds":
                image.seek(MAIN_BYTES)
                header = bytearray(image.read(512))
                struct.pack_into("<I", header, 8, 33)
                struct.pack_into("<Q", header, 32, checksum(header[:32]))
                image.seek(MAIN_BYTES)
                image.write(header)
            elif label in ("bad-undo-metadata", "bad-undo-data"):
                offset = MAIN_BYTES + 512 + (META_BYTES if label == "bad-undo-data" else 0) + 17
                image.seek(offset)
                original = image.read(1)
                image.seek(offset)
                image.write(bytes([original[0] ^ 0xff]))
        untouched = disk.read_bytes()
        guest = Minik(network=False, disk=disk, iso=normal,
                      disk_options=",readonly=on" if label == "readonly-undo" else "")
        try:
            startup = guest.until("minik> ")
            contains(startup, "/data unavailable")
            assert "PANIC" not in startup, startup
            guest.halt()
        finally:
            guest.close()
            log_guest(directory, label, guest)
        assert disk.read_bytes() == untouched, "unsafe recovery modified image"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", type=Path,
                        help="private baseline ISO; also isolates target, embedded and MicroPython outputs")
    parser.add_argument("--operation", choices=tuple(OPERATIONS),
                        help="limit mutation cuts to one operation; default keeps the full suite")
    args = parser.parse_args()
    if args.iso and args.iso.resolve() == (ROOT / "build/minik.iso").resolve():
        parser.error("--iso must not select the normal ISO")
    # All artifacts are disposable and exclusively beneath this worktree.
    with tempfile.TemporaryDirectory(prefix="filesystem-crash-", dir=ROOT / "build") as temporary:
        directory = Path(temporary)
        normal = directory / "normal.iso"
        shutil.copyfile(args.iso or ROOT / "build/minik.iso", normal)
        base, legacy = seed(directory)
        before = base.read_bytes()
        completed = {}
        disk = directory / "cut.img"
        operations = {args.operation: OPERATIONS[args.operation]} if args.operation else OPERATIONS
        for name, (command, _) in operations.items():
            shutil.copyfile(base, disk)
            guest = Minik(network=False, disk=disk, iso=normal)
            try:
                contains(guest.until("minik> "), "/data mounted (v4")
                assert guest.command(command) == "minik> ", (name, guest.transcript)
                guest.halt()
            finally:
                guest.close()
                log_guest(directory, f"{name}-ack", guest)
            completed[name] = disk.read_bytes()
            validate(completed[name])
            assert completed[name][:MAIN_BYTES] != before[:MAIN_BYTES]
        cuts = 0
        recovery_seed = directory / "recover.img"
        phases = dict.fromkeys(phase for _, selected in operations.values() for phase in selected)
        for phase in phases:
            iso = build_iso(directory, phase, private=bool(args.iso))
            for name, (command, phases) in operations.items():
                if phase not in phases:
                    continue
                shutil.copyfile(base, disk)
                kill_at(directory, f"{name}-{phase}-cut", disk, iso, phase, command)
                if name == "gap" and phase == "main-data":
                    shutil.copyfile(disk, recovery_seed)
                elif args.operation and phase == "main-dirty":
                    shutil.copyfile(disk, recovery_seed)
                recovered = reboot(directory, f"{name}-{phase}-reboot", disk, normal)
                validate(recovered)
                allowed = (before[:MAIN_BYTES], completed[name][:MAIN_BYTES]) if phase == "undo-cleared" else (before[:MAIN_BYTES],)
                assert recovered[:MAIN_BYTES] in allowed, (name, phase, "neither exact old nor allowed exact new")
                assert not any(recovered[MAIN_BYTES:MAIN_BYTES + 512]), "live undo after recovery"
                cuts += 1
            print(f"Crash phase {phase}: exact recovery verified", flush=True)
        data_undo = not args.operation or args.operation in ("replace", "overwrite", "gap")
        for phase in RECOVERY_PHASES if data_undo else RECOVERY_PHASES[2:]:
            iso = build_iso(directory, phase, private=bool(args.iso))
            shutil.copyfile(recovery_seed, disk)
            kill_at(directory, f"{phase}-cut", disk, iso, phase)
            recovered = reboot(directory, f"{phase}-retry", disk, normal)
            validate(recovered)
            assert recovered[:MAIN_BYTES] == before[:MAIN_BYTES], "second-cut recovery failed"
            cuts += 1
        # Negative control: the same dirty-write cut on original v3 cannot recover.
        iso = build_iso(directory, "main-dirty", private=bool(args.iso))
        shutil.copyfile(legacy, disk)
        kill_at(directory, "v3-negative-cut", disk, iso, "main-dirty", "write /data/old replacement-text")
        damaged = disk.read_bytes()
        reboot(directory, "v3-negative-reboot", disk, normal, mounted=False)
        assert disk.read_bytes() == damaged, "legacy rejection modified image"
        # Invalid undo and read-only pending undo must not touch the main image.
        negative_controls(directory, recovery_seed, normal, data_undo)
        # Keep a concise durable evidence log, not dozens of temporary ISOs/images.
        report = ROOT / "build/filesystem-crash-test.log"
        with report.open("wb") as output:
            for log in sorted(directory.glob("*.log")):
                if not log.name.endswith("-build.log"):
                    output.write(log.name.encode() + b"\n" + log.read_bytes() + b"\n")
        print(f"Filesystem crash recovery: {cuts} v4 SIGKILL cuts plus v3 negative control, exact rollback, interrupted recovery, invalid/read-only undo OK")
    # Leave the standard build with fault hooks disabled.
    env = {k: v for k, v in os.environ.items() if k != "MINIK_FS_CRASH_PHASE"}
    options = []
    if args.iso:
        env.update(CARGO_TARGET_DIR="/work/build/v4-proof-target", CARGO_BUILD_JOBS="2")
        options = [f"ISO={args.iso}", "ISO_ROOT=build/v4-proof-root", *private_build()]
    subprocess.run(["make", "-j2", "image", *options], cwd=ROOT, check=True,
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                   env=env)


if __name__ == "__main__":
    main()
