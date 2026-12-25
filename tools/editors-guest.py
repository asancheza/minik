#!/usr/bin/env python3
"""Real editors on a private v4 disk and real pyte ANSI terminal grid.

Requires the merged C/shell/FPU image. Never opens the user's VM or publisher key.
"""
import argparse
from pathlib import Path
import runpy
import select
import os
import tempfile
import time

import pyte
from smoke import Minik, ROOT, contains, free_pages

compat = runpy.run_path(str(ROOT / "tools/c-compat.py"))
CAPTURE_LIMIT = 512 * 1024


class Terminal(Minik):
    def __init__(self, columns=80, rows=24, **kwargs):
        super().__init__(**kwargs)
        guest = self

        class Screen(pyte.Screen):
            def write_process_input(self, data):
                # Replies are calculated by the real terminal emulator from
                # cursor/grid state, not a scripted fake editor transcript.
                guest.send(data.encode("ascii"))

        self.screen = Screen(columns, rows)
        self.stream = pyte.ByteStream(self.screen)

    def send(self, data):
        self.process.stdin.write(data)
        self.process.stdin.flush()

    def pump(self, timeout=0.1):
        if not select.select([self.process.stdout], [], [], timeout)[0]:
            return
        chunk = os.read(self.process.stdout.fileno(), 8192)
        if not chunk:
            raise AssertionError(f"guest exited unexpectedly: {self.process.poll()}")
        self.transcript.extend(chunk)
        self.pending.extend(chunk)
        if len(self.transcript) > CAPTURE_LIMIT:
            raise AssertionError("bounded guest transcript exceeded 512 KiB")
        self.stream.feed(chunk)

    def until(self, text, timeout=30):
        needle = text.encode()
        deadline = time.monotonic() + timeout
        while needle not in self.pending:
            if time.monotonic() >= deadline:
                raise AssertionError(f"timeout waiting for {text!r}")
            self.pump()
        end = self.pending.index(needle) + len(needle)
        result = bytes(self.pending[:end])
        del self.pending[:end]
        return result.decode(errors="replace").replace("\r", "")

    def screen_until(self, text, timeout=30):
        deadline = time.monotonic() + timeout
        while text not in "\n".join(self.screen.display):
            if time.monotonic() >= deadline:
                raise AssertionError(f"missing screen text {text!r}: {self.screen.display}")
            self.pump()
        self.pending.clear()

    def settle(self, seconds=0.5):
        deadline = time.monotonic() + seconds
        while time.monotonic() < deadline:
            self.pump(0.05)
        self.pending.clear()

    def launch(self, name, path):
        self.launch_command(f"/data/{name} {path}")

    def launch_command(self, command):
        # Reset the external emulator, so old editor cells cannot satisfy a
        # new launch assertion. Its actual new cursor state drives DSR replies.
        self.screen.reset()
        self.pending.clear()
        self.send(command.encode() + b"\r")


def exercise(guest, name):
    path = f"/data/{name}.txt"
    guest.launch(name, path)
    guest.screen_until("alpha")
    guest.screen_until("beta")
    guest.send(b"X")
    guest.screen_until("Xalpha")
    guest.send(b"\x06" if name == "kilo" else b"\x17")
    guest.screen_until("Search")
    guest.send(b"beta\r")
    guest.settle()
    # The matching line must be at the actual cursor, not just somewhere
    # in a scripted transcript. Kilo scrolls it to the top.
    row = 0 if name == "kilo" else 2
    assert guest.screen.cursor.y == row, (name, guest.screen.cursor)
    assert guest.screen.display[row].startswith("beta")
    guest.send(b"\x06" if name == "kilo" else b"\x17")
    guest.screen_until("Search")
    guest.send(b"absent")
    guest.settle()
    guest.send(b"\x1b" if name == "kilo" else b"\x03")
    guest.settle()
    guest.send(b"\x1b[H\x1b[A\x1b[H")
    guest.settle()
    if name == "kilo":
        guest.send(b"\x13")
        guest.screen_until("bytes written on disk")
        guest.send(b"\x11")
    else:
        guest.send(b"\x0f")
        guest.screen_until("Write to File:")
        guest.send(b"\r")
        guest.screen_until("Wrote")
        guest.send(b"\x18")
    guest.until("minik> ")
    contains(guest.command(
        f"python -c print(open('{path}','rb').read()==b'Xalpha\\nbeta\\n')"), "True\n")
    guest.launch(name, path)
    guest.screen_until("Xalpha")
    guest.send(b"Y")
    guest.screen_until("YXalpha")
    if name == "kilo":
        for _ in range(4):
            guest.send(b"\x11")
            time.sleep(0.1)
    else:
        guest.send(b"\x18")
        guest.screen_until("Save modified buffer")
        guest.send(b"n")
    guest.until("minik> ")
    contains(guest.command(
        f"python -c print(open('{path}','rb').read()==b'Xalpha\\nbeta\\n')"), "True\n")


def permission_checks(guest, name):
    path = f"/data/{name}.txt"
    contains(guest.command(f"control chmod 000 {path}"), "minik> ")
    guest.launch_command(f"control run 1001 1001 0 /data/{name} {path}")
    if name == "kilo":
        guest.until("Permission denied")
    else:
        guest.screen_until("Permission denied")
        guest.send(b"\x18")
    guest.until("minik> ")
    contains(guest.command(f"control chmod 444 {path}"), "minik> ")
    guest.launch_command(f"control run 1001 1001 0 /data/{name} {path}")
    guest.screen_until("Xalpha")
    guest.send(b"Z")
    guest.screen_until("ZXalpha")
    if name == "kilo":
        guest.send(b"\x13")
        guest.screen_until("Permission denied")
        for _ in range(4):
            guest.send(b"\x11")
            time.sleep(0.1)
    else:
        guest.send(b"\x0f")
        guest.screen_until("Write to File:")
        guest.send(b"\r")
        guest.screen_until("Permission denied")
        guest.send(b"\x03")
        guest.settle()
        guest.send(b"\x18")
        guest.screen_until("Save modified buffer")
        guest.send(b"n")
    guest.until("minik> ")
    contains(guest.command(f"control chmod 644 {path}"), "minik> ")
    contains(guest.command(
        f"python -c print(open('{path}','rb').read()==b'Xalpha\\nbeta\\n')"), "True\n")


def new_file_check(guest, name):
    path = f"/data/new-{name}.txt"
    guest.launch(name, path)
    guest.screen_until("Kilo editor" if name == "kilo" else "New File")
    guest.send(b"X")
    guest.settle()
    if name == "kilo":
        guest.send(b"\x13")
        guest.screen_until("bytes written on disk")
        guest.send(b"\x11")
    else:
        guest.send(b"\x0f")
        guest.screen_until("Write to File:")
        guest.send(b"\r")
        guest.screen_until("Wrote")
        guest.send(b"\x18")
    guest.until("minik> ")
    contains(guest.command(
        f"python -c print(open('{path}','rb').read()==b'X\\n')"), "True\n")
    contains(guest.command(f"control stat {path}"), "mode=644")


def run(cpus, iso):
    started = time.monotonic()
    with tempfile.TemporaryDirectory(prefix=f"editors-v4-{cpus}-", dir=ROOT / "build") as directory:
        root = Path(directory)
        source, disk = root / "source.img", root / "private.img"
        compat["provision"](source, version=4)
        guest = Terminal(cpus=cpus, network=False, disk=source, iso=iso)
        try:
            contains(guest.until("minik> "), "/data mounted (v4")
            guest.halt()
        finally:
            guest.close()
        original = source.read_bytes()
        text = root / "fixture.txt"
        text.write_bytes(b"alpha\nbeta\n")
        additions = []
        for name in ("kilo", "nano"):
            additions += [f"/data/{name}={ROOT / 'build/editors/dist' / name}",
                          f"/data/{name}.txt={text}"]
        compat["image_tools"]["upgrade"](source, disk, version=4, additions=additions)
        guest = Terminal(cpus=cpus, network=False, disk=disk, iso=iso)
        try:
            contains(guest.until("minik> "), "/data mounted (v4")
            baseline = free_pages(guest.command("mem"))
            for name in ("kilo", "nano"):
                exercise(guest, name)
                new_file_check(guest, name)
                assert free_pages(guest.command("mem")) == baseline
            guest.halt()
        finally:
            (ROOT / f"build/editors-guest-{cpus}.log").write_bytes(guest.transcript)
            guest.close()
        committed = disk.read_bytes()
        compat["image_tools"]["validate_image"](committed)
        guest = Terminal(cpus=cpus, network=False, disk=disk, iso=iso,
                         disk_options=",readonly=on")
        try:
            contains(guest.until("minik> "), "/data mounted (v4")
            for name in ("kilo", "nano"):
                path = f"/data/{name}.txt"
                contains(guest.command(
                    f"python -c print(open('{path}','rb').read()==b'Xalpha\\nbeta\\n')"), "True\n")
                guest.launch(name, path)
                guest.screen_until("Xalpha")
                guest.send(b"Z")
                guest.screen_until("ZXalpha")
                if name == "kilo":
                    guest.send(b"\x13")
                    guest.screen_until("Can't save")
                    for _ in range(4):
                        guest.send(b"\x11")
                        time.sleep(0.1)
                else:
                    guest.send(b"\x0f")
                    guest.screen_until("Write to File:")
                    guest.send(b"\r")
                    guest.screen_until("Read-only filesystem")
                    guest.send(b"\x03")
                    guest.settle()
                    guest.send(b"\x18")
                    guest.screen_until("Save modified buffer")
                    guest.send(b"n")
                guest.until("minik> ")
            guest.halt()
        finally:
            (ROOT / f"build/editors-guest-readonly-{cpus}.log").write_bytes(guest.transcript)
            guest.close()
        assert disk.read_bytes() == committed, "readonly editor altered private v4 disk"
        assert source.read_bytes() == original, "editor altered source fixture"
    print(f"PASS editors: CPUs={cpus}, 128 MiB, real ANSI grid, exact bytes, "
          f"new0644/v4/readonly; elapsed={time.monotonic() - started:.1f}s")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cpus", nargs="+", type=int, choices=(1, 2, 4), default=[1])
    parser.add_argument("--iso", type=Path, default=ROOT / "build/editors/minik.iso")
    args = parser.parse_args()
    iso = args.iso.resolve()
    if ROOT.resolve() not in iso.parents or not iso.is_file():
        parser.error("--iso must be an existing ISO inside this private checkout")
    for cpus in args.cpus:
        run(cpus, iso)
