#!/usr/bin/env python3
"""Exercise genuine editor sources with a real bounded POSIX PTY.

This proves upstream editing/backend interactions, not Minik syscalls or v4.
"""
import errno
import fcntl
from pathlib import Path
import os
import pty
import re
import select
import struct
import subprocess
import tempfile
import termios
import time
import pyte

ROOT = Path(__file__).resolve().parent.parent
LIMIT = 512 * 1024


class Editor:
    def __init__(self, name, path, emulate=True, columns=80, rows=24, native_pty=False):
        self.master, slave = pty.openpty()
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", rows, columns, 0, 0))
        self.original_state = termios.tcgetattr(slave)
        def child_setup():
            os.umask(0)
            if native_pty:
                os.setsid()
                fcntl.ioctl(0, termios.TIOCSCTTY, 0)

        executable = name + "-pty" if native_pty else name
        self.process = subprocess.Popen(
            [str(ROOT / "build/editors/host" / executable), str(path)],
            stdin=slave, stdout=slave, stderr=slave, close_fds=True,
            preexec_fn=child_setup,
        )
        os.close(slave)
        self.output = bytearray()
        editor = self

        class Screen(pyte.Screen):
            def write_process_input(self, data):
                assert not native_pty, "PTY metadata path must not request ANSI size replies"
                os.write(editor.master, data.encode("ascii"))

        self.screen = Screen(columns, rows)
        self.stream = pyte.ByteStream(self.screen) if emulate else None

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
                if self.stream is not None:
                    self.stream.feed(data)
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
        for name in ("nano", "kilo"):
            for columns, rows in ((80, 24), (172, 62)):
                path = Path(directory) / f"{name}-pty-{columns}-{rows}.txt"
                editor = Editor(name, path, columns=columns, rows=rows, native_pty=True)
                try:
                    editor.drain()
                    assert editor.process.poll() is None, bytes(editor.output[-2000:])
                    editor.key(b"PTY size")
                    assert "PTY size" in "\n".join(editor.screen.display)
                    if name == "nano":
                        editor.key(b"\x0f")
                        assert b"Wrote" in editor.key(b"\r")
                        editor.key(b"\x18")
                    else:
                        assert b"bytes written on disk" in editor.key(b"\x13")
                        editor.key(b"\x11")
                    editor.finish()
                    assert path.read_bytes() == b"PTY size\n"
                    assert b"\x1b[6n" not in editor.output
                    assert b"\x1b[9999;9999H" not in editor.output
                    assert termios.tcgetattr(editor.master) == editor.original_state
                    print(f"{name}: host PTY metadata {columns}x{rows}, no DSR, save/quit/restore passed")
                finally:
                    editor.close()
        for columns, rows in ((172, 62), (300, 60), (20, 5)):
            path = Path(directory) / f"nano-{columns}-{rows}.txt"
            editor = Editor("nano", path, columns=columns, rows=rows)
            try:
                editor.drain()
                assert editor.process.poll() is None, bytes(editor.output[-2000:])
                editor.key(b"wide terminal")
                assert "wide terminal" in "\n".join(editor.screen.display)
                editor.key(b"\x0f")
                assert b"Wrote" in editor.key(b"\r"), bytes(editor.output[-2000:])
                editor.key(b"\x18")
                editor.finish()
                assert path.read_bytes() == b"wide terminal\n"
                assert editor.screen.cursor.x < columns and editor.screen.cursor.y < rows
                print(f"nano: real {columns}x{rows} DSR, render, save and quit passed")
            finally:
                editor.close()
        for name in ("kilo", "nano"):
            path = Path(directory) / (name + ".txt")
            path.write_bytes(b"alpha\nbeta\n")
            editor = Editor(name, path)
            try:
                screen = editor.drain()
                assert b"alpha" in screen and b"beta" in screen, screen[-2000:]
                assert b"\x1b[" in screen, "must render real ANSI screen"
                if name == "kilo":
                    editor.key(b"\x04")
                    assert editor.process.poll() is None, "raw Ctrl-D is a byte, not EOF"
                editor.key(b"X")
                # Exercise upstream literal search and cancellation.
                prompt = editor.key(b"\x06" if name == "kilo" else b"\x17")
                assert b"Search" in prompt, prompt[-2000:]
                found = editor.key(b"beta\r")
                positions = re.findall(rb"\x1b\[(\d+);(\d+)H", found)
                expected_row = b"1" if name == "kilo" else b"3"
                assert positions[-1] == (expected_row, b"1"), (name, positions[-1])
                if name == "kilo":
                    assert found.rsplit(b"\x1b[H", 1)[-1].startswith(b"beta")
                editor.key(b"\x06" if name == "kilo" else b"\x17")
                editor.key(b"missing")
                cancelled = editor.key(b"\x1b" if name == "kilo" else b"\x03")
                if name == "nano":
                    assert b"Cancelled" in cancelled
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
            failure_path = Path(directory) / (name + "-save-failure")
            editor = Editor(name, failure_path)
            try:
                editor.drain()
                editor.key(b"X")
                failure_path.mkdir()
                if name == "kilo":
                    failed = editor.key(b"\x13")
                    assert b"Can't save" in failed and b"Is a directory" in failed
                    for _ in range(4):
                        editor.key(b"\x11")
                else:
                    editor.key(b"\x0f")
                    failed = editor.key(b"\r")
                    if b"Save file under DIFFERENT NAME?" in failed:
                        failed = editor.key(b"y")
                    if b"OVERWRITE?" in failed:
                        failed = editor.key(b"y")
                    assert b"directory" in failed, failed[-2000:]
                    editor.key(b"\x03")
                    editor.key(b"\x18")
                    editor.key(b"n")
                editor.finish()
                assert failure_path.is_dir() and list(failure_path.iterdir()) == []
                print(f"{name}: real failed save does not claim success or mutate directory")
            finally:
                editor.close()
            created = Path(directory) / (name + "-new.txt")
            editor = Editor(name, created)
            try:
                editor.drain()
                editor.key(b"X")
                if name == "kilo":
                    assert b"bytes written on disk" in editor.key(b"\x13")
                    editor.key(b"\x11")
                else:
                    editor.key(b"\x0f")
                    assert b"Wrote" in editor.key(b"\r")
                    editor.key(b"\x18")
                editor.finish()
                assert created.read_bytes() == b"X\n"
                # With umask zero, this checks the exact requested native
                # creation mode, not a coincidental host umask conversion.
                assert created.stat().st_mode & 0o777 == 0o644
                print(f"{name}: real new-file save requests native fixed 0644 mode")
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
            editor = Editor(name, path, emulate=False)
            try:
                editor.drain(1)
                assert editor.process.wait(timeout=3) == 1
                assert b"terminal" in editor.output or b"screen" in editor.output
                assert termios.tcgetattr(editor.master) == editor.original_state
                print(f"{name}: missing DSR fails explicitly and restores actual terminal")
            finally:
                editor.close()


if __name__ == "__main__":
    run()
