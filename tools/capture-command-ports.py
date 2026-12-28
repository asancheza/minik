#!/usr/bin/env python3
"""Capture real native command ports on an isolated MinikFSv4 disk."""
import argparse
import gzip
import hashlib
import json
from pathlib import Path
import runpy
import tempfile
import zipfile

from smoke import ROOT, contains, free_pages

editors = runpy.run_path(str(ROOT / "tools/editors-guest.py"))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--verify-file-output", action="store_true")
    parser.add_argument("--verify-exclusive-output", action="store_true")
    parser.add_argument("--verify-errors", action="store_true")
    parser.add_argument("--cpus", type=int, choices=(2, 4), default=2)
    parser.add_argument("--tools", nargs="+", choices=("sed", "awk", "gzip", "gunzip", "unzip"),
                        default=("sed", "awk", "gzip", "gunzip", "unzip"))
    args = parser.parse_args()
    if (args.verify_file_output or args.verify_exclusive_output) and \
            set(args.tools) != {"sed", "awk", "gzip", "gunzip", "unzip"}:
        parser.error("file-output scenarios require all five tools")
    args.output.mkdir(parents=True, exist_ok=True)
    binaries = {
        "sed": ROOT / "build/text-tools/dist/sed",
        "awk": ROOT / "build/text-tools/dist/awk",
        **{name: ROOT / f"build/ports-compression/{name}"
           for name in ("gzip", "gunzip", "unzip")},
    }
    binaries = {name: path for name, path in binaries.items() if name in args.tools}
    with tempfile.TemporaryDirectory(prefix="command-captures-", dir=ROOT / "build") as directory:
        root = Path(directory)
        source, disk = root / "source.img", root / "commands.img"
        editors["compat"]["provision"](source, version=4)
        guest = editors["Terminal"](cpus=args.cpus, network=False, disk=source, iso=args.iso)
        try:
            contains(guest.until("minik> ", timeout=120), "/data mounted (v4")
            guest.halt()
        finally:
            guest.close()
        text = root / "ports.txt"
        text.write_bytes(b"alpha=2\nbeta=3\n")
        archive = root / "tools.zip"
        with zipfile.ZipFile(archive, "w", compression=zipfile.ZIP_DEFLATED) as output:
            output.writestr("native/readme.txt", b"Native ZIP extraction\n")
        additions = [f"/data/bin/{name}={path}" for name, path in binaries.items()]
        additions += [f"/data/ports.txt={text}", f"/data/tools.zip={archive}"]
        if args.verify_errors and {"gunzip", "unzip"}.intersection(args.tools):
            oversized = b"x" * (2097152 + 1)
            if "gunzip" in args.tools:
                compressed = root / "limit.gz"
                compressed.write_bytes(gzip.compress(oversized, mtime=0))
                additions.append(f"/data/limit.gz={compressed}")
            if "unzip" in args.tools:
                oversized_zip = root / "limit.zip"
                with zipfile.ZipFile(oversized_zip, "w",
                                     compression=zipfile.ZIP_DEFLATED) as output:
                    output.writestr("zip-limit", oversized)
                additions.append(f"/data/limit.zip={oversized_zip}")
        editors["compat"]["image_tools"]["upgrade"](source, disk, version=4, additions=additions)
        guest = editors["Terminal"](cpus=args.cpus, network=False, disk=disk, iso=args.iso)
        try:
            contains(guest.until("minik> ", timeout=120), "/data mounted (v4")
            contains(guest.command("cd /data"), "minik> ")
            for name, commands in (
                ("sed", [(r"/data/bin/sed -E 's/(alpha|beta)=([0-9]+)/item:\2/g' /data/ports.txt",
                          "item:2\nitem:3\n")]),
                ("awk", [(r"""/data/bin/awk -F= '{sum += $2} END {printf "total=%.2f\nsin(1)=%.6f\n", sum, sin(1)}' /data/ports.txt""",
                          "total=5.00\nsin(1)=0.841471\n")]),
                ("gzip", [("/data/bin/gzip -c /data/ports.txt > /data/ports.txt.gz", ""),
                          ("/data/bin/gzip -t /data/ports.txt.gz", ""),
                          ("control stat /data/ports.txt.gz", "size=")]),
                ("gunzip", [("/data/bin/gunzip -c /data/ports.txt.gz", "alpha=2\nbeta=3\n")]),
                ("unzip", [("/data/bin/unzip -l /data/tools.zip", "native/readme.txt"),
                           ("/data/bin/unzip -t /data/tools.zip", "")]),
            ):
                if name not in args.tools:
                    continue
                baseline = free_pages(guest.command("mem"))
                guest.screen.reset()
                for command, expected in commands:
                    result = guest.command(command, timeout=90)
                    assert "sh: exit status" not in result, result
                    contains(result, expected)
                cells = [[guest.screen.buffer[y][x]._asdict() for x in range(80)]
                         for y in range(24)]
                (args.output / f"{name}.json").write_text(json.dumps({
                    "name": name, "columns": 80, "rows": 24, "cpus": args.cpus,
                    "memory_mib": 128, "command": "; ".join(command for command, _ in commands),
                    "cells": cells,
                }) + "\n")
                assert free_pages(guest.command("mem")) == baseline, name
                print(f"PASS native {name}: real output, capture and exact frame recovery", flush=True)
            if args.verify_errors:
                for name, command, status in (
                    ("sed", "/data/bin/sed -E '[' /data/ports.txt", 1),
                    ("awk", "/data/bin/awk 'BEGIN { print ( }' /data/ports.txt", 2),
                    ("gzip", "/data/bin/gzip -t /data/ports.txt", 1),
                    ("gunzip", "/data/bin/gunzip -c /data/ports.txt", 1),
                    ("unzip", "/data/bin/unzip -t /data/ports.txt", 1),
                ):
                    if name not in args.tools:
                        continue
                    baseline = free_pages(guest.command("mem"))
                    result = guest.command(command, timeout=90)
                    contains(result, f"sh: exit status {status}\n")
                    assert free_pages(guest.command("mem")) == baseline, name
                    print(f"PASS native {name}: rejected invalid input, status {status}, "
                          "exact frame recovery", flush=True)
                assert guest.command("cat /data/ports.txt") == \
                    "alpha=2\nbeta=3\nminik> "
                if "unzip" in args.tools:
                    result = guest.command("/data/bin/unzip -t /data/tools.zip")
                    assert result == "minik> ", result
                for name, command, target, diagnostic in (
                    ("gunzip", "/data/bin/gunzip -dk /data/limit.gz",
                     "/data/limit", "output exceeds 2 MiB"),
                    ("unzip", "/data/bin/unzip /data/limit.zip",
                     "/data/zip-limit", "unsafe, unsupported or oversized entry"),
                ):
                    if name not in args.tools:
                        continue
                    baseline = free_pages(guest.command("mem"))
                    absent = guest.command(f"control stat {target}")
                    result = guest.command(command, timeout=180)
                    contains(result, diagnostic)
                    contains(result, "sh: exit status 1\n")
                    assert guest.command(f"control stat {target}") == absent, name
                    assert free_pages(guest.command("mem")) == baseline, name
                    print(f"PASS native {name}: rejected 2 MiB + 1 decoded bytes, "
                          "no partial output, exact frame recovery", flush=True)
            if args.verify_file_output or args.verify_exclusive_output:
                for name, commands in (
                    ("gzip-force", [
                        ("/data/bin/gzip -fk /data/ports.txt", ""),
                        ("/data/bin/gzip -t /data/ports.txt.gz", ""),
                        ("/data/bin/gzip -cd /data/ports.txt.gz", "alpha=2\nbeta=3\n")]),
                    ("gunzip-force", [
                        ("/data/bin/gunzip -fk /data/ports.txt.gz", ""),
                        ("/data/bin/sed -n p /data/ports.txt", "alpha=2\nbeta=3\n")]),
                    ("unzip-overwrite", [
                        ("/data/bin/unzip -o /data/tools.zip", ""),
                        ("/data/bin/sed -n p /data/native/readme.txt", "Native ZIP extraction\n")]),
                ):
                    baseline = free_pages(guest.command("mem"))
                    for command, expected in commands:
                        result = guest.command(command, timeout=90)
                        assert result == expected + "minik> ", (command, result)
                    assert free_pages(guest.command("mem")) == baseline, name
                    print(f"PASS native {name}: real file output and exact frame recovery",
                          flush=True)
                for name, target, command, restore, expected in (
                    ("gzip", "/data/ports.txt.gz",
                     "/data/bin/gzip -k /data/ports.txt",
                     "/data/bin/gzip -fk /data/ports.txt",
                     "/data/bin/gzip -cd /data/ports.txt.gz"),
                    ("gunzip", "/data/ports.txt",
                     "/data/bin/gunzip -k /data/ports.txt.gz",
                     "/data/bin/gunzip -fk /data/ports.txt.gz",
                     "/data/bin/sed -n p /data/ports.txt"),
                    ("unzip", "/data/native/readme.txt",
                     "/data/bin/unzip /data/tools.zip",
                     "/data/bin/unzip -o /data/tools.zip",
                     "/data/bin/sed -n p /data/native/readme.txt"),
                ):
                    baseline = free_pages(guest.command("mem"))
                    assert guest.command(f"echo protected > {target}") == "minik> "
                    result = guest.command(command, timeout=90)
                    contains(result, "sh: exit status 1")
                    assert guest.command(f"/data/bin/sed -n p {target}") == "protected\nminik> "
                    assert guest.command(restore, timeout=90) == "minik> "
                    data = "Native ZIP extraction\n" if name == "unzip" else "alpha=2\nbeta=3\n"
                    assert guest.command(expected, timeout=90) == data + "minik> "
                    assert free_pages(guest.command("mem")) == baseline, name
                    print(f"PASS native {name}: refused default overwrite, preserved sentinel, "
                          "explicit overwrite restored actual bytes", flush=True)
            if args.verify_exclusive_output:
                failures = []
                for name, setup, command, checks in (
                    ("gzip", "/data/bin/sed -n p /data/ports.txt > /data/default-gzip.txt",
                     "/data/bin/gzip -k /data/default-gzip.txt", [
                         ("/data/bin/gzip -t /data/default-gzip.txt.gz", ""),
                         ("/data/bin/gunzip -c /data/default-gzip.txt.gz",
                          "alpha=2\nbeta=3\n"),
                         ("/data/bin/sed -n p /data/default-gzip.txt",
                          "alpha=2\nbeta=3\n")]),
                    ("gunzip", "/data/bin/gzip -c /data/ports.txt > /data/default-gunzip.txt.gz",
                     "/data/bin/gunzip -k /data/default-gunzip.txt.gz", [
                         ("/data/bin/gzip -t /data/default-gunzip.txt.gz", ""),
                         ("/data/bin/sed -n p /data/default-gunzip.txt",
                          "alpha=2\nbeta=3\n")]),
                    ("unzip", None, "/data/bin/unzip -d fresh /data/tools.zip", [
                         ("/data/bin/sed -n p /data/fresh/native/readme.txt",
                          "Native ZIP extraction\n")]),
                ):
                    baseline = free_pages(guest.command("mem"))
                    if setup:
                        result = guest.command(setup, timeout=90)
                        assert result == "minik> ", (setup, result)
                    result = guest.command(command, timeout=90)
                    if result != "minik> ":
                        failures.append((command, result))
                        print(f"FAIL native {name}: default creation:\n{result}", flush=True)
                    else:
                        for check, expected in checks:
                            result = guest.command(check, timeout=90)
                            assert result == expected + "minik> ", (check, result)
                        print(f"PASS native {name}: default creation and actual bytes",
                              flush=True)
                    assert free_pages(guest.command("mem")) == baseline, name
                assert not failures, ("native default-output failures", failures)
            contains(guest.command("echo command-ports-shell-ok"), "command-ports-shell-ok\n")
            guest.halt()
            (args.output / "binaries.json").write_text(json.dumps({
                name: hashlib.sha256(path.read_bytes()).hexdigest()
                for name, path in binaries.items()
            }, indent=2) + "\n")
        except Exception:
            print(guest.transcript.decode(errors="replace")[-12000:])
            raise
        finally:
            (args.output / "guest.log").write_bytes(guest.transcript)
            guest.close()
    print(f"PASS genuine command ports: private Minik, {args.cpus} CPUs, 128 MiB")


if __name__ == "__main__":
    main()
