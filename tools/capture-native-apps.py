#!/usr/bin/env python3
"""Capture real native guest terminal cells, never the interactive user's VM."""
import argparse
import hashlib
import json
from pathlib import Path
import runpy
import tempfile

from smoke import ROOT, contains

editors = runpy.run_path(str(ROOT / "tools/editors-guest.py"))


def capture(guest, name, output, command=None):
    columns, rows = guest.screen.columns, guest.screen.lines
    cells = [[guest.screen.buffer[y][x]._asdict() for x in range(columns)]
             for y in range(rows)]
    (output / f"{name}.json").write_text(json.dumps({
        "name": name, "columns": columns, "rows": rows, "cpus": 2,
        "memory_mib": 128, "command": command or name, "cells": cells,
    }) + "\n")


def capture_tools(guest, output):
    for name, command, expected in (
        ("top", "top", "PID user-us kernel-us"),
        ("calc", "/data/calc 6*7+100/4", "67"),
        ("json", "/data/json /data/gallery.json", '"native"'),
        ("mdview", "/data/mdview /data/gallery.md", "Native terminal tools"),
    ):
        guest.command("clear")
        guest.screen.reset()
        contains(guest.command(command), expected)
        capture(guest, name, output, command)
        print(f"PASS {name}: captured real native output", flush=True)

    for name, command, marker, keys, expected, exit_key in (
        ("sysmon", "/data/sysmon", "no per-process CPU/RSS ABI", b"", None, b"q"),
        ("tetris", "/data/tetris", "600ms gravity, no wall kicks", b" p", "Paused", b"q"),
        ("2048", "/data/2048", "Arrows/WASD move", b"asdw", None, b"q"),
        ("sudoku", "/data/sudoku", "Bold: given", b"dd4", None, b"q"),
        ("snake", "snake", "180 ms per step", b"p", "Paused", b"q"),
        ("mines", "mines", "Native Minesweeper", b" ", None, b"q"),
        ("connect4", "connect4", "Native Connect4", b"aaa\rd\ra\rd\ra\r", "Moves: 5", b"q"),
        ("less", "/data/less /data/gallery-lines.txt", "/ search n next", b" ", "line-20", b"q"),
        ("notes", "/data/notes", "q/Ctrl-C quit | arrows", b" \x13", "Saved", b"q"),
        ("edit", "/data/edit /data/prueba.txt", "Ctrl-D delete", b"Z\x13", "Saved", b"\x11"),
    ):
        baseline = editors["free_pages"](guest.command("mem"))
        guest.launch_command(command)
        guest.screen_until(marker)
        if keys:
            guest.send(keys)
        if expected:
            guest.screen_until(expected)
        guest.settle()
        capture(guest, name, output, command)
        guest.send(exit_key)
        guest.until("minik> ")
        assert editors["free_pages"](guest.command("mem")) == baseline, name
        print(f"PASS {name}: native input/capture/exit/exact frame recovery", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--native-dir", type=Path)
    parser.add_argument("--columns", type=int, default=80)
    parser.add_argument("--rows", type=int, default=24)
    parser.add_argument("--all-apps", action="store_true",
                        help="Also capture native monitors, games, viewers and tools")
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="native-captures-", dir=ROOT / "build") as directory:
        root = Path(directory)
        source, disk = root / "source.img", root / "capture.img"
        editors["compat"]["provision"](source, version=4)
        guest = editors["Terminal"](cpus=2, network=False, disk=source)
        try:
            contains(guest.until("minik> ", timeout=120), "/data mounted (v4")
            guest.halt()
        finally:
            guest.close()
        text = root / "prueba.txt"
        text.write_bytes(b"Minik native ports\nThis file lives on MinikFSv4.\nCtrl-O saves; Ctrl-X exits.\n")
        additions = [f"/data/prueba.txt={text}"]
        if args.all_apps:
            fixtures = {
                "gallery.md": b"# Native terminal tools\n\n## Our own kernel\n- Rust x86_64, ring-3 applications\n- Private MinikFSv4 persistent storage\n\n## Try the tools\n```\ntop\ncalc 6*7\ntetris\nsnake\n```\n",
                "gallery.json": b'{"os":"Minik","native":true,"games":["tetris","snake","2048","sudoku"],"memory_mib":128}\n',
                "gallery-lines.txt": "".join(
                    f"line-{index:02d}  Native Minik terminal viewer\n"
                    for index in range(1, 46)).encode(),
                "notes.db": b"[ ] Explore the native terminal tools\n[x] Boot the original Rust kernel\n",
            }
            for name, data in fixtures.items():
                path = root / name
                path.write_bytes(data)
                additions.append(f"/data/{name}={path}")
        catalog = json.loads((ROOT / "docs/pkg/catalog.json").read_bytes())
        packages = {package["name"]: package for package in catalog["packages"]}
        names = ["nano", "kilo", "jq"]
        if args.all_apps:
            names += ["calc", "json", "mdview", "sysmon", "tetris", "2048",
                      "sudoku", "less", "notes", "edit"]
        binary_hashes = {}
        for name in names:
            binary = ROOT / "docs/pkg" / packages[name]["path"]
            if args.native_dir and name in ("nano", "kilo"):
                binary = args.native_dir / name
            else:
                assert hashlib.sha256(binary.read_bytes()).hexdigest() == packages[name]["sha256"], name
            additions.append(f"/data/{name}={binary}")
            binary_hashes[name] = hashlib.sha256(binary.read_bytes()).hexdigest()
        editors["compat"]["image_tools"]["upgrade"](source, disk, version=4, additions=additions)
        guest = editors["Terminal"](cpus=2, network=False, disk=disk,
                                   columns=args.columns, rows=args.rows)
        try:
            contains(guest.until("minik> ", timeout=120), "/data mounted (v4")
            for name, exit_key in (("nano", b"\x18"), ("kilo", b"\x11")):
                baseline = editors["free_pages"](guest.command("mem"))
                guest.launch_command(f"/data/{name} /data/prueba.txt")
                guest.screen_until("Minik native ports")
                guest.settle()
                capture(guest, name, args.output, f"/data/{name} /data/prueba.txt")
                guest.send(b"X")
                if name == "nano":
                    guest.send(b"\x0f")
                    guest.screen_until("Write to File:")
                    guest.send(b"\r")
                    guest.screen_until("Wrote")
                else:
                    guest.send(b"\x13")
                    guest.screen_until("bytes written on disk")
                guest.send(exit_key)
                guest.until("minik> ")
                expected = "XMinik native ports" if name == "nano" else "XXMinik native ports"
                contains(guest.command("cat /data/prueba.txt"), expected)
                assert editors["free_pages"](guest.command("mem")) == baseline
                print(f"PASS {name}: real {args.columns}x{args.rows} render/save/exact frame recovery", flush=True)
            guest.command("clear")
            guest.screen.reset()
            output = guest.command('/data/jq -M -n \'{"os":"Minik","ports":["nano","kilo","jq"]}\'')
            contains(output, '"os": "Minik"')
            capture(guest, "jq", args.output,
                    '/data/jq -M -n \'{"os":"Minik","ports":["nano","kilo","jq"]}\'')
            if args.all_apps:
                capture_tools(guest, args.output)
            guest.halt()
            (args.output / "guest.log").write_bytes(guest.transcript)
            (args.output / "binaries.json").write_text(
                json.dumps(binary_hashes, indent=2) + "\n")
        finally:
            guest.close()
    print("PASS: captured genuine native apps on Minik, 2 CPUs / 128 MiB")


if __name__ == "__main__":
    main()
