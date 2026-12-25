#!/usr/bin/env python3
"""Exercise genuine editor sources with a real bounded POSIX PTY.

This proves upstream editing/backend interactions, not Minik syscalls or v4.
"""
import errno
import fcntl
from pathlib import Path
import os
import pty
import select
import struct
import subprocess
import tempfile
import termios
import time

ROOT = Path(__file__).resolve().parent.parent
LIMIT = 512 * 1024


class Editor:
    def __init__(self, name, path):
        self.master, slave = pty.openpty()
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 80, 0, 0))
        self.process = subprocess.Popen(
            [str(ROOT / "build/editors/host" / name), str(path)],
            stdin=slave, stdout=slave, stderr=slave, close_fds=True,
        )
        os.close(slave)
        self.output = bytearray()

    def drain(self, duration=0.3):
        deadline = time.monotonic() + duration
        start = len(self.output)
        while time.monotonic() < deadline:
            if select.select([self.master], [], [], 0.02)[0]:
                try:
                    data = os.read(self.master, 8192)
                except OSError as error:
                    if error.errno == errno.EIO:
                        break
                    raise
                if not data:
                    break
                self.output.extend(data)
                if len(self.output) > LIMIT:
                    raise AssertionError("editor capture exceeded bounded limit")
        return bytes(self.output[start:])

    def key(self, data):
        os.write(self.master, data)
        return self.drain()

    def finish(self):
        self.drain()
        result = self.process.wait(timeout=3)
        assert result == 0, (result, bytes(self.output[-2000:]))

    def close(self):
        if self.process.poll() is None:
            self.process.kill()
            self.process.wait()
        os.close(self.master)


def run():
    with tempfile.TemporaryDirectory(prefix="minik-editor-host-") as directory:
        for name in ("kilo", "nano"):
            path = Path(directory) / (name + ".txt")
            path.write_bytes(b"alpha\nbeta\n")
            editor = Editor(name, path)
            try:
                screen = editor.drain()
                assert b"alpha" in screen and b"beta" in screen, screen[-2000:]
                assert b"\x1b[" in screen, "must render real ANSI screen"
                editor.key(b"X")
                # Exercise upstream literal search and cancellation.
                prompt = editor.key(b"\x06" if name == "kilo" else b"\x17")
                assert b"Search" in prompt, prompt[-2000:]
                editor.key(b"beta")
                editor.key(b"\x1b" if name == "kilo" else b"\x03")
                # Move to first line, home, insert, then actual upstream save.
                editor.key(b"\x1b[H")
                editor.key(b"\x1b[A\x1b[H")
                if name == "kilo":
                    saved = editor.key(b"\x13")
                    assert b"bytes written on disk" in saved, saved[-2000:]
                    editor.key(b"\x11")
                else:
                    prompt = editor.key(b"\x0f")
                    assert b"Write to File:" in prompt, prompt[-2000:]
                    saved = editor.key(b"\r")
                    assert b"Wrote" in saved, saved[-2000:]
                    editor.key(b"\x18")
                editor.finish()
                assert path.read_bytes() == b"Xalpha\nbeta\n", (name, path.read_bytes())
                print(f"{name}: genuine render/search/cancel/navigation/save/quit passed")
            finally:
                editor.close()
            # Cancel a modified buffer without writing anything to disk.
            editor = Editor(name, path)
            try:
                editor.drain()
                editor.key(b"Y")
                if name == "kilo":
                    for _ in range(4):
                        editor.key(b"\x11")
                else:
                    prompt = editor.key(b"\x18")
                    assert b"Save modified buffer" in prompt, prompt[-2000:]
                    editor.key(b"n")
                editor.finish()
                assert path.read_bytes() == b"Xalpha\nbeta\n"
                print(f"{name}: unsaved quit preserves original bytes")
            finally:
                editor.close()


if __name__ == "__main__":
    run()
