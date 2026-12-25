#!/usr/bin/env python3
"""Exercise genuine native Vim on disposable v4/v5 disks, never a live image."""
import argparse
import os
from pathlib import Path
import runpy
import tempfile
import time

from smoke import Minik, ROOT, contains, free_pages
from stage_user import load_image, verify

editors = runpy.run_path(str(ROOT / "tools/editors-guest.py"))
Terminal = editors["Terminal"]
compat = editors["compat"]


def launch(guest, path):
    guest.launch_command(f"/data/vim -u NONE -i NONE {path}")


def run(cpus, columns=80, rows=24, version=4):
    started = time.monotonic()
    dimensions = {"columns": columns, "rows": rows}
    suffix = "" if (columns, rows) == (80, 24) else f"-{columns}x{rows}"
    if version != 4:
        suffix += f"-v{version}"
    iso = Path(os.environ.get("MINIK_TEST_ISO", ROOT / "build/vim/minik.iso"))
    binary = (ROOT / "build/vim/dist/vim").read_bytes()
    verify((ROOT / "target/x86_64-unknown-none/release/vim").read_bytes(), binary)
    _, segments = load_image(binary)
    pages = sum((address % 4096 + memsz + 4095) // 4096
                for address, _, _, memsz, _, _, _ in segments)
    assert len(binary) <= 2 * 1024 * 1024 and pages + 24 < 512
    assert all(flags & 3 != 3 for _, _, _, _, flags, _, _ in segments)
    with tempfile.TemporaryDirectory(prefix=f"vim-v{version}-{cpus}-", dir=ROOT / "build/vim") as directory:
        root = Path(directory)
        source, disk = root / "source.img", root / "private.img"
        compat["provision"](source, version=4)
        guest = Terminal(cpus=cpus, network=False, disk=source, iso=iso, **dimensions)
        try:
            contains(guest.until("minik> "), "/data mounted (v4")
            guest.halt()
        finally:
            guest.close()
        original = source.read_bytes()
        fixture = root / "fixture.txt"
        fixture.write_bytes(b"alpha\nbeta\n")
        compat["image_tools"]["upgrade"](source, disk, version=version, additions=[
            f"/data/vim={ROOT / 'build/vim/dist/vim'}",
            f"/data/vim.txt={fixture}",
            f"/data/truncate.txt={fixture}",
        ])
        assert source.read_bytes() == original
        guest = Terminal(cpus=cpus, network=False, disk=disk, iso=iso, **dimensions)
        try:
            contains(guest.until("minik> "), f"/data mounted (v{version}")
            baseline = free_pages(guest.command("mem"))
            version_output = guest.command("/data/vim --version")
            contains(version_output, "VIM - Vi IMproved 9.1")
            contains(version_output, "Modified by Minik native port")
            contains(version_output, "-writebackup")
            contains(version_output, "-title")
            launch(guest, "/data/vim.txt")
            guest.screen_until("alpha")
            guest.screen_until("beta")
            guest.send(b"iX")
            guest.screen_until("Xalpha")
            guest.send(b"\x1b")
            guest.settle()
            guest.send(b"/beta\r")
            guest.settle()
            assert guest.screen.cursor.y == 1, guest.screen.cursor
            assert guest.screen.display[1].startswith("beta")
            guest.send(b":wq\r")
            guest.until("minik> ")
            contains(guest.command(
                "python -c print(open('/data/vim.txt','rb').read()==b'Xalpha\\nbeta\\n')"),
                "True\n")
            assert free_pages(guest.command("mem")) == baseline
            launch(guest, "/data/truncate.txt")
            guest.screen_until("alpha")
            guest.send(b"ggdd")
            guest.settle()
            guest.send(b":wq\r")
            guest.until("minik> ")
            contains(guest.command(
                "python -c print(open('/data/truncate.txt','rb').read()==b'beta\\n')"),
                "True\n")
            assert free_pages(guest.command("mem")) == baseline
            launch(guest, "/data/vim.txt")
            guest.screen_until("Xalpha")
            guest.send(b"iY")
            guest.screen_until("YXalpha")
            guest.send(b"\x1b")
            guest.settle()
            guest.send(b":q\r")
            guest.screen_until("No write since last change")
            guest.send(b":q!\r")
            guest.until("minik> ")
            launch(guest, "/data/new-vim.txt")
            guest.screen_until("New File")
            guest.send(b"iNew Vim")
            guest.screen_until("New Vim")
            guest.send(b"\x1b")
            guest.settle()
            guest.send(b":wq\r")
            guest.until("minik> ")
            contains(guest.command(
                "python -c print(open('/data/new-vim.txt','rb').read()==b'New Vim\\n')"),
                "True\n")
            contains(guest.command("control stat /data/new-vim.txt"), "mode=644")
            launch(guest, "/data/vim.txt")
            guest.screen_until("Xalpha")
            guest.send(b":e /data/new-vim.*\r")
            guest.screen_until("New Vim")
            guest.send(b":q\r")
            guest.until("minik> ")
            guest.command("cd /data")
            launch(guest, "./vim.txt")
            guest.screen_until("Xalpha")
            guest.send(b":q\r")
            guest.until("minik> ")
            assert free_pages(guest.command("mem")) == baseline
            guest.halt()
        finally:
            (ROOT / f"build/vim/guest-{cpus}{suffix}.log").write_bytes(guest.transcript)
            guest.close()
        committed = disk.read_bytes()
        if version == 5:
            from minikfs5 import validate
            with disk.open("rb") as image:
                validate(image)
        else:
            compat["image_tools"]["validate_image"](committed)
        guest = Terminal(cpus=cpus, network=False, disk=disk, iso=iso,
                         disk_options=",readonly=on", **dimensions)
        try:
            contains(guest.until("minik> "), f"/data mounted (v{version}")
            contains(guest.command(
                "python -c print(open('/data/vim.txt','rb').read()==b'Xalpha\\nbeta\\n')"),
                "True\n")
            launch(guest, "/data/vim.txt")
            guest.screen_until("Xalpha")
            guest.send(b"iZ")
            guest.screen_until("ZXalpha")
            guest.send(b"\x1b")
            guest.settle()
            guest.send(b":w!\r")
            guest.screen_until("Can't open file for writing")
            guest.send(b":q!\r")
            guest.until("minik> ")
            guest.halt()
        finally:
            (ROOT / f"build/vim/guest-readonly-{cpus}{suffix}.log").write_bytes(guest.transcript)
            guest.close()
        assert disk.read_bytes() == committed
        guest = Minik(cpus=cpus, network=False, disk=disk, iso=iso)
        try:
            contains(guest.until("minik> "), f"/data mounted (v{version}")
            output = guest.command("/data/vim -u NONE -i NONE -T ansi /data/vim.txt")
            contains(output, "ANSI DSR size:")
            contains(guest.command("echo terminal-restored"), "terminal-restored\n")
            guest.halt()
        finally:
            (ROOT / f"build/vim/guest-no-dsr-{cpus}{suffix}.log").write_bytes(guest.transcript)
            guest.close()
    print(f"Vim: native open/insert/search/save/truncate/quit/dirty-quit/new-file/glob/"
          f"reboot/readonly/no-DSR/frame recovery "
          f"passed at 128 MiB CPU={cpus} terminal={columns}x{rows} v{version} "
          f"in {time.monotonic() - started:.1f}s")
    print(f"Vim: ELF={len(binary)} PT_LOAD={sum(s[3] for s in segments)} "
          f"load_pages={pages}; libc heap cap=384 pages, actual peak unmeasured")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cpus", type=int, choices=(1, 2, 4), default=1)
    parser.add_argument("--columns", type=int, default=80)
    parser.add_argument("--rows", type=int, default=24)
    parser.add_argument("--format", type=int, choices=(4, 5), default=4)
    args = parser.parse_args()
    if not 20 <= args.columns <= 9999 or not 5 <= args.rows <= 9999:
        parser.error("terminal size requires 20..9999 columns and 5..9999 rows")
    run(args.cpus, args.columns, args.rows, args.format)
