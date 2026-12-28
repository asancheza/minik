#!/usr/bin/env python3
"""Reduced Linux306 compatibility: original toolchains, private V5 disks, no services."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import runpy
import shutil
import struct
import subprocess
import tempfile

from smoke import ROOT, Minik, contains, free_pages


def elf_budget(path):
    data = path.read_bytes()
    phoff = struct.unpack_from("<Q", data, 32)[0]
    phnum = struct.unpack_from("<H", data, 56)[0]
    bias = 0x400000 if struct.unpack_from("<H", data, 16)[0] == 3 else 0
    image, backed, readonly = set(), set(), set()
    tls = []
    for index in range(phnum):
        kind, flags, offset, address, _, files, memory, align = struct.unpack_from(
            "<IIQQQQQQ", data, phoff + index * 56)
        if kind == 7:
            tls.append({"file_bytes": files, "memory_bytes": memory, "alignment": align})
        if kind != 1 or memory == 0:
            continue
        first = (address + bias) & ~4095
        last = (address + bias + memory + 4095) & ~4095
        pages = set(range(first, last, 4096))
        image.update(pages)
        if files:
            backed.update(range(first, (address + bias + files + 4095) & ~4095, 4096))
        if flags & 2 == 0:
            readonly.update(pages)
    addresses = sorted(image) + list(range(0x70000000 - 65536, 0x70000000, 4096))
    previous, tables = [None] * 3, 1
    for address in addresses:
        for index, shift in enumerate((39, 30, 21)):
            key = address >> shift
            if previous[index] != key:
                tables += 1
                previous[index] = key
    resident = len(image) + 16 + tables
    records = (resident + 509) // 510
    return {"image_pages": len(image), "file_backed_pages": len(backed),
            "zero_only_image_pages": len(image - backed), "readonly_pages": len(readonly),
            "stack_pages": 16, "initial_heap_pages": 0, "root_and_table_pages": tables,
            "ownership_record_pages": records, "preflight_owned_pages": resident + records,
            "tls": tls}


def private_iso(run):
    tree = run / "iso"
    shutil.copytree(ROOT / "build/iso", tree)
    (tree / "boot/limine/limine.conf").write_text(
        "timeout: 0\nserial: yes\n/Linux306 compatibility\n"
        "    protocol: limine\n    path: boot():/boot/minik\n"
        "    kaslr: no\n    cmdline: minik.boot=cli\n")
    iso = run / "minik.iso"
    subprocess.run([
        "xorriso", "-as", "mkisofs", "-quiet", "-b", "boot/limine/limine-bios-cd.bin",
        "-no-emul-boot", "-boot-load-size", "4", "-boot-info-table",
        "--efi-boot", "boot/limine/limine-uefi-cd.bin", "-efi-boot-part",
        "--efi-boot-image", "--protective-msdos-label", str(tree), "-o", str(iso),
    ], check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    subprocess.run(["/opt/limine/limine", "bios-install", str(iso)], check=True,
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    return iso


def build(run):
    cc = ["x86_64-linux-gnu-gcc", "-O2", "-Wall", "-Wextra", "-Werror",
          "-mno-red-zone", "-Wl,--build-id=none"]
    raw = ["-nostdlib", "-fno-builtin", "-fno-stack-protector"]
    source = ROOT / "tools"
    for name, flags, file in (
        ("gnu", ["-static", "-no-pie"], "linux-probe.c"),
        ("pie", ["-fPIE", "-pie", "-Wl,--no-dynamic-linker"], "linux-probe.c"),
        ("file-probe", ["-D_GNU_SOURCE", "-static", "-no-pie"], "linux-file-probe.c"),
        ("libsmall.so", ["-D_GNU_SOURCE", "-fPIC", "-shared", "-Wl,-Bsymbolic"],
         "linux-file-probe.c"),
    ):
        subprocess.run(cc + raw + flags + ["-o", str(run / name), str(source / file)],
                       check=True)
    subprocess.run(cc + raw + ["-fPIE", "-pie", "-Wl,--no-as-needed",
                   "-L", str(run), "-lsmall", "-o", str(run / "linked"),
                   str(source / "linux-probe.c")], check=True)
    musl = ROOT / "build/musl/install/bin/musl-gcc"
    if not musl.is_file():
        raise FileNotFoundError("Build musl1.2.5 in build/musl/install; see docs/linux.md")
    subprocess.run([str(musl), *cc[1:], "-static", "-no-pie", "-o", str(run / "musl"),
                    str(source / "linux-musl-probe.c")], check=True)
    loader = run / "ld.so"
    shutil.copyfile("/usr/x86_64-linux-gnu/lib/ld-linux-x86-64.so.2", loader)
    assert hashlib.sha256(loader.read_bytes()).hexdigest() == (
        "0eae8509658fdb9310562b8814c198bff579f0314b1dcd4500d1556bf4cc7d0e")
    (run / "sample").write_bytes(bytes(index % 251 for index in range(5003)))
    (run / "heavy").write_bytes(b"\xdd" * (270 * 4096))
    return ("gnu", "pie", "file-probe", "libsmall.so", "linked", "musl",
            "ld.so", "sample", "heavy")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cpus", type=int, choices=(2, 4), required=True)
    args = parser.parse_args()
    base = ROOT / "build/linux-compat"
    base.mkdir(exist_ok=True)
    run = Path(tempfile.mkdtemp(prefix=f"run-{args.cpus}-", dir=base))
    print(f"Evidence: {run}", flush=True)
    names = build(run)
    iso = private_iso(run)
    blank, disk = run / "blank.img", run / "programs.img"
    runpy.run_path(str(ROOT / "tools/disk-image.py"))["provision"](blank)
    formatter = Minik(network=False, cpus=args.cpus, disk=blank, iso=iso)
    try:
        formatter.until("minik> ")
        formatter.halt()
    finally:
        (run / "format.log").write_bytes(formatter.transcript)
        formatter.close()
    runpy.run_path(str(ROOT / "tools/upgrade-image.py"))["upgrade"](
        blank, disk, additions=[f"/data/{name}={run / name}" for name in names], version=5)
    guest = Minik(network=False, cpus=args.cpus, disk=disk, iso=iso)
    results = []
    complete = False
    try:
        guest.until("minik> ")
        baseline = free_pages(guest.command("mem"))
        guest.command("export LINUX_PROBE=local-only")
        for name in ("gnu", "pie"):
            output = guest.command(f'linux /data/{name} "argument with spaces" ""')
            for marker in ("linux: stack/auxv/BSS OK", "linux: env OK",
                           "linux: ENOSYS/native collision OK", "linux: files OK",
                           "exit status 37"):
                contains(output, marker)
            results.append(name)
        output = guest.command("linux /data/musl musl-local")
        for marker in ("musl: startup/argv/TLS=73", "musl: malloc/free OK",
                       "musl: mmap/mprotect/munmap OK", "exit status 37"):
            contains(output, marker)
        results.append("musl")
        for mode, marker in (
            ("", "linux: eager file/offset/stat/EOF/private/rollback OK"),
            ("time", "linux: UTC/monotonic/timeval/resolution/pointer clocks OK"),
            ("fds", "linux: actual console/pipe/file objects/owner/access flags OK"),
            ("heap", "linux: contiguous heap growth/full VMA table/holes/protection/file isolation OK"),
        ):
            output = guest.command(f"linux /data/file-probe {mode}")
            contains(output, marker)
            contains(output, "exit status 37")
            assert free_pages(guest.command("mem")) == baseline, mode
            results.append(f"file-{mode or 'map'}")
        contains(guest.command("linux /data/ld.so --help"), "Usage:")
        output = guest.command("linux /data/ld.so --library-path /data --list /data/linked")
        contains(output, "libsmall.so => /data/libsmall.so")
        assert "exit status" not in output, output
        results.extend(("original-loader-help", "original-loader-shared-list"))
        for mode in ("readonly", "none", "x-disabled", "eof"):
            contains(guest.command(f"linux /data/file-probe {mode}"), "exit status 142")
            assert free_pages(guest.command("mem")) == baseline, mode
            results.append(f"fault-{mode}")
        output = guest.command("linux /data/musl spin &")
        job = re.search(r"\[(\d+)\] (\d+)", output)
        assert job, output
        if "musl: TLS spin ready" not in output:
            guest.until("musl: TLS spin ready")
        listing = guest.command("ps")
        child = re.search(rf"(?m)^(\d+) {job[2]} \S+ ", listing)
        assert child, listing
        guest.command(f"kill {child[1]}")
        guest.command("jobs")
        guest.process.stdin.write(b"echo Linux-cancel-settled\r")
        guest.process.stdin.flush()
        guest.until("\nLinux-cancel-settled\r\n")
        guest.until("minik> ")
        assert free_pages(guest.command("mem")) == baseline, "cancellation/reclaim"
        results.append("Linux-PID-TLS-cancellation")
        contains(guest.command("probe linux"), "checked request and reserved arguments OK")
        contains(guest.command("echo native-preserved"), "native-preserved")
        guest.command("mem")
        guest.halt()
        stacks = re.findall(rb"dispatch stack used=(\d+) budget=(\d+) margin=(\d+)",
                            guest.transcript)
        assert len(stacks) == args.cpus and all(int(row[2]) >= 8192 for row in stacks), stacks
        complete = True
    finally:
        (run / "guest.log").write_bytes(guest.transcript)
        guest.close()
        artifacts = [run / name for name in names] + [run / "guest.log", iso,
                     run / "iso/boot/minik"]
        (run / "manifest.json").write_text(json.dumps({
            "cpus": args.cpus, "linux_spawn": 306, "pages": 512, "vmas": 32,
            "user_stack_bytes": 65536, "kernel_stack_bytes": 65536,
            "complete": complete, "source_revision": os.environ.get("SOURCE_SHA"),
            "passed_cases": results, "node_supported": False,
            "stack_measurements": [list(map(int, row)) for row in re.findall(
                rb"dispatch stack used=(\d+) budget=(\d+) margin=(\d+)", guest.transcript)],
            "elf_preflight": {name: elf_budget(run / name) for name in names
                              if name not in ("sample", "heavy")},
            "artifacts": [{"path": str(path.relative_to(run)), "bytes": path.stat().st_size,
                           "sha256": hashlib.sha256(path.read_bytes()).hexdigest()}
                          for path in artifacts],
        }, indent=2) + "\n")
    print(f"PASS Linux306/{args.cpus}CPU: {len(results)} cases, exact reclaim, halt", flush=True)


if __name__ == "__main__":
    main()
