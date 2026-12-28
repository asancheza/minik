#!/usr/bin/env python3
"""Build fixture-only SH variants and test the isolated Console runtime natively."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shlex
import shutil
import subprocess
import tempfile

from smoke import Minik, ROOT
from minikwm import Monitor, provision

BASE = ROOT / "target/console-runtime/x86_64-unknown-none/release"
PRODUCTION_ISO = ROOT / "build/console-runtime.iso"
FIXTURE = ROOT / "tools/console-contract-fixture.rs"
CANONICAL_FIXTURE = "ff4cc71a0fb596eacf7cbbf85f3a845d2d430458659d306f025d29949aa01d93"
USER_FLAGS = "-C link-arg=-Tuser/linker.ld -C relocation-model=static -C code-model=small -C no-redzone=yes"
KERNEL_FLAGS = "-C link-arg=-Tkernel/linker.ld -C relocation-model=static -C code-model=kernel -C no-redzone=yes"
MARKERS = (
    "CONSOLE_FIXTURE_EXCLUSIVE_READ_AND_RECLAIM_OK",
    "CONSOLE_FIXTURE_EPOCH_AT_AND_ALIASES_OK",
    "CONSOLE_FIXTURE_ENDPOINT_CLOSE_PENDING_OK",
    "CONSOLE_CONTEXT_IDENTITY_PENDING_ACTIVE_PREFLIGHT_OK",
    "CONSOLE_CONTEXT_SID_RECEIVER_JAIL_AND_NO_REVIVAL_OK",
    "CONSOLE_CONTEXT_DISTINCT_ISSUER_CONTROLLER_AND_SID_OK",
    "CONSOLE_FIXTURE_READONLY_DEATH_RECLAIM_OK",
)


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def write_json(path, value):
    path.write_text(json.dumps(value, indent=2) + "\n")


def source_hashes():
    files = [ROOT / "Cargo.toml", ROOT / "Cargo.lock"]
    for package in ("kernel", "abi"):
        files.extend(path for path in (ROOT / package).rglob("*")
                     if path.is_file() and path.suffix in (".rs", ".toml", ".ld", ".S", ".s"))
    return {str(path.relative_to(ROOT)): digest(path) for path in sorted(set(files))}


def build(args):
    assert re.fullmatch(r"[a-zA-Z0-9_-]+", args.name), args.name
    output = (ROOT / "build/console-runtime-gates" / args.name).resolve()
    output.mkdir(parents=True, exist_ok=False)
    libraries = list((BASE / "deps").glob("libminik_user-*.rlib"))
    assert len(libraries) == 1, libraries
    library = libraries[0]
    original_iso = digest(PRODUCTION_ISO)
    sources = source_hashes()
    originals = {path.name: digest(path) for path in sorted((BASE / "embedded").iterdir()) if path.is_file()}
    embedded = output / "embedded"
    shutil.copytree(BASE / "embedded", embedded)
    raw_sh = output / "fixture-sh-unstripped"
    flags = ["--cfg", "context_controller_pending"] if args.pending else []
    rustc = [
        "rustc", *flags, "--edition", "2021", "--crate-name", "minik_console_fixture",
        "--target", "x86_64-unknown-none", "-C", "panic=abort", "-C", "opt-level=s",
        *shlex.split(USER_FLAGS),
        "--extern", f"minik_user={library}", "-L", f"dependency={BASE / 'deps'}",
        str(FIXTURE), "-o", str(raw_sh),
    ]
    subprocess.run(rustc, cwd=ROOT, check=True)
    subprocess.run(["x86_64-linux-gnu-objcopy", "--strip-all", str(raw_sh), str(embedded / "sh")], check=True)
    target = ROOT / "target" / f"console-gate-{args.name}"
    environment = dict(os.environ, MINIK_USER_DIR=str(embedded), CARGO_TARGET_DIR=str(target),
                       CARGO_TARGET_X86_64_UNKNOWN_NONE_RUSTFLAGS=KERNEL_FLAGS, CARGO_BUILD_JOBS="2")
    subprocess.run(["cargo", "build", "--offline", "--locked", "--release", "--target",
                    "x86_64-unknown-none", "-p", "minik-kernel", "-j2"],
                   cwd=ROOT, env=environment, check=True)
    kernel = output / "minik-kernel"
    shutil.copyfile(target / "x86_64-unknown-none/release/minik-kernel", kernel)
    iso = output / "fixture.iso"
    with (output / "iso-build.log").open("wb") as log:
        subprocess.run(["xorriso", "-indev", str(PRODUCTION_ISO), "-outdev", str(iso),
                        "-boot_image", "any", "replay", "-map", str(kernel), "/boot/minik",
                        "-commit", "-end"], check=True, stdout=log, stderr=subprocess.STDOUT)
        subprocess.run(["/opt/limine/limine", "bios-install", str(iso)],
                       check=True, stdout=log, stderr=subprocess.STDOUT)
    assert source_hashes() == sources, "runtime inputs changed during private fixture build"
    assert digest(PRODUCTION_ISO) == original_iso, "production ISO changed"
    assert {path.name: digest(path) for path in (BASE / "embedded").iterdir() if path.is_file()} == originals
    for name, value in originals.items():
        if name != "sh":
            assert digest(embedded / name) == value, name
    report = dict(
        name=args.name, context_controller_pending=args.pending,
        canonical_fixture_sha256=CANONICAL_FIXTURE, adapted_fixture_sha256=digest(FIXTURE),
        fixture_only_adaptation="active endpoint close replaces unavailable shutdown301; no half-close claim",
        user_rlib_path=str(library), user_rlib_sha256=digest(library), user_flags=USER_FLAGS,
        kernel_flags=KERNEL_FLAGS, kernel_source_sha256=sources, embedded_original_sha256=originals,
        embedded_fixture_sh_sha256=digest(embedded / "sh"), raw_fixture_sh_sha256=digest(raw_sh),
        kernel=str(kernel), kernel_sha256=digest(kernel), iso=str(iso), iso_sha256=digest(iso),
        production_iso_sha256=original_iso, driver_sha256=digest(Path(__file__)),
        rustc=rustc, kernel_cfg_variants=False,
    )
    write_json(output / "manifest.json", report)
    print(output / "manifest.json", flush=True)


def prepare(args):
    args.evidence.mkdir(parents=True, exist_ok=True)
    output = Path(tempfile.mkdtemp(prefix="fresh-source-", dir=args.evidence)).resolve()
    disk = output / "source.img"
    provision(disk)
    guest = Minik(iso=PRODUCTION_ISO, disk=disk, network=False, cpus=2)
    try:
        guest.until("minik> ", timeout=120)
        guest.halt()
    finally:
        (output / "format.log").write_bytes(guest.transcript)
        guest.close()
    write_json(output / "source.json", dict(
        source_disk=str(disk), source_disk_sha256=digest(disk),
        production_iso_sha256=digest(PRODUCTION_ISO),
        fresh_zero_provision_then_native_format=True, desktop_startup=False,
    ))
    print(output / "source.json", flush=True)


def run(args):
    manifest = json.loads(args.manifest.read_text())
    iso = Path(manifest["iso"])
    assert digest(iso) == manifest["iso_sha256"]
    assert digest(Path(manifest["kernel"])) == manifest["kernel_sha256"]
    original = digest(args.source_disk)
    args.evidence.mkdir(parents=True, exist_ok=True)
    output = Path(tempfile.mkdtemp(prefix=f"console-{args.cpus}-{args.input}-", dir=args.evidence)).resolve()
    disk = output / "copy.img"
    shutil.copyfile(args.source_disk, disk)
    guest = Minik(iso=iso, disk=disk, network=False, cpus=args.cpus,
                  qmp=output / "qmp.sock",
                  qemu_args=("-vga", "std", "-global", "VGA.vgamem_mb=32"))
    monitor = None
    try:
        monitor = Monitor(output / "qmp.sock")
        guest.until("CONSOLE_FIXTURE_INPUT_READY", timeout=120)
        if args.input == "uart":
            guest.process.stdin.write(b"Q\rR\r")
            guest.process.stdin.flush()
        else:
            # Like the UART burst, queue both cooked lines before nonblocking reads.
            transitions = (
                ("shift", True), ("q", True), ("q", False), ("shift", False),
                ("ret", True), ("ret", False),
                ("shift", True), ("r", True), ("r", False), ("shift", False),
                ("ret", True), ("ret", False),
            )
            monitor.command("input-send-event", {"events": [
                {"type": "key", "data": {"down": down, "key": {"type": "qcode", "data": code}}}
                for code, down in transitions
            ]})
        for marker in MARKERS:
            guest.until(marker, timeout=120)
        guest.until("minik: halted", timeout=120)
        assert guest.process.wait(timeout=10) == 33, "actual guest HALT must exit 33"
        guards = [[int(v) for v in row] for row in re.findall(
            rb"smp: CPU (\d+) dispatch stack used=(\d+) budget=(\d+) margin=(\d+)",
            guest.transcript)]
        assert sorted(row[0] for row in guards) == list(range(args.cpus)), guards
        assert all(budget == 65536 and used + margin == budget and margin >= 8192
                   for _, used, budget, margin in guards), guards
        assert digest(disk) == original, "fixture wrote its fresh persistent disk"
        assert digest(args.source_disk) == original, "source disk changed"
        assert b"user panic:" not in guest.transcript and b"MINIK PANIC" not in guest.transcript
        write_json(output / "results.json", dict(
            cpus=args.cpus, ram_mib=128, input=args.input,
            actual_input="UART Q/CR/R/CR" if args.input == "uart" else "QMP PS2 SHIFT+Q/ret/SHIFT+R/ret",
            context_controller_pending=manifest["context_controller_pending"],
            manifest_sha256=digest(args.manifest), fixture_sh_sha256=manifest["embedded_fixture_sh_sha256"],
            kernel_sha256=manifest["kernel_sha256"], iso_sha256=manifest["iso_sha256"],
            driver_sha256=digest(Path(__file__)), source_disk_sha256=original,
            source_and_run_disk_unchanged=True, milestones=list(MARKERS), guards=guards,
            exact_reclamation_asserted_by_native_fixture=True, halted=True, exit_status=33,
        ))
        print(output / "results.json", flush=True)
    finally:
        (output / "serial.log").write_bytes(guest.transcript)
        if monitor:
            monitor.close()
        guest.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    builder = commands.add_parser("build")
    builder.add_argument("--name", required=True)
    builder.add_argument("--pending", action="store_true")
    preparer = commands.add_parser("prepare")
    preparer.add_argument("--evidence", type=Path, required=True)
    runner = commands.add_parser("run")
    runner.add_argument("--manifest", type=Path, required=True)
    runner.add_argument("--source-disk", type=Path, required=True)
    runner.add_argument("--evidence", type=Path, required=True)
    runner.add_argument("--cpus", type=int, choices=(2, 4), required=True)
    runner.add_argument("--input", choices=("uart", "ps2"), required=True)
    args = parser.parse_args()
    {"build": build, "prepare": prepare, "run": run}[args.command](args)


if __name__ == "__main__":
    main()
