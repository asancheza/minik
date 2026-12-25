#!/usr/bin/env python3
"""Capture real native guest terminal cells, never the interactive user's VM."""
import argparse
import json
from pathlib import Path
import runpy
import tempfile

from smoke import ROOT, contains

editors = runpy.run_path(str(ROOT / "tools/editors-guest.py"))


def capture(guest, name, output):
    columns, rows = guest.screen.columns, guest.screen.lines
    cells = [[guest.screen.buffer[y][x]._asdict() for x in range(columns)]
             for y in range(rows)]
    (output / f"{name}.json").write_text(json.dumps({
        "name": name, "columns": columns, "rows": rows, "cpus": 2,
        "memory_mib": 128, "cells": cells,
    }) + "\n")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--native-dir", type=Path)
    parser.add_argument("--columns", type=int, default=80)
    parser.add_argument("--rows", type=int, default=24)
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
        catalog = json.loads((ROOT / "docs/pkg/catalog.json").read_bytes())
        packages = {package["name"]: package for package in catalog["packages"]}
        for name in ("nano", "kilo", "jq"):
            binary = ROOT / "docs/pkg" / packages[name]["path"]
            if args.native_dir and name in ("nano", "kilo"):
                binary = args.native_dir / name
            additions.append(f"/data/{name}={binary}")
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
                capture(guest, name, args.output)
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
            capture(guest, "jq", args.output)
            guest.halt()
            (args.output / "guest.log").write_bytes(guest.transcript)
        finally:
            guest.close()
    print("PASS: captured genuine nano, kilo and jq on Minik, 2 CPUs / 128 MiB")


if __name__ == "__main__":
    main()
