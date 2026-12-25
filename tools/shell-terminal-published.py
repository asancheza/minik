#!/usr/bin/env python3
"""Unchanged public ABI-1 TUIs, direct and pkg execution, raw/cooked boundaries."""
import hashlib
import importlib.util
from pathlib import Path
import tempfile
import sys

from smoke import Minik, ROOT, contains, free_pages

spec = importlib.util.spec_from_file_location("optional_apps", ROOT / "tools/optional-apps.py")
apps = importlib.util.module_from_spec(spec)
spec.loader.exec_module(apps)


def main():
    names = ("edit", "calc", "less", "sysmon", "httpd", "json", "notes",
             "mdview", "2048", "tetris", "sudoku")
    originals = {path: hashlib.sha256(path.read_bytes()).hexdigest()
                 for path in (ROOT / "docs/pkg" / f"{name}-0.1.0.elf" for name in names)}
    assert len(originals) == 11
    with tempfile.TemporaryDirectory(prefix="terminal-published-", dir=ROOT / "build") as directory:
        root = Path(directory)
        empty = root / "empty.img"
        apps.PROVISION(empty)
        guest = Minik(network=False, disk=empty)
        try:
            guest.until("minik> ", timeout=120)
            guest.halt()
        finally:
            guest.close()
        source = root / "apps.img"
        additions = apps.fixtures(root)
        additions += [f"/data/apps/{path.name.removesuffix('-0.1.0.elf')}={path}"
                      for path in originals]
        apps.UPGRADE(empty, source, additions=additions)
        state = root / "state"
        state.write_text("MINIK-PKG-STATE-2\n" + "".join(
            f"R {path.name.removesuffix('-0.1.0.elf')} 0.1.0 {path.stat().st_size} {digest} -\n"
            for path, digest in originals.items()))
        lock = root / "lock"
        lock.write_bytes(b"")
        image = root / "installed-fixture.img"
        apps.UPGRADE(source, image, additions=[
            f"/data/apps/.state={state}", f"/data/apps/.lock={lock}"])
        for cpus in (1, 2, 4):
            guest = Minik(network=False, cpus=cpus, disk=image)
            try:
                guest.until("minik> ", timeout=120)
                for path in originals:
                    guest.command(f"control chmod 555 /data/apps/{path.name.removesuffix('-0.1.0.elf')}")
                guest.command("control chmod 644 /data/apps/.state")
                guest.command("control chmod 644 /data/apps/.lock")
                baseline = free_pages(guest.command("mem"))
                for mode in ("raw", "cooked"):
                    guest.command(f"terminal {mode}")
                    for prefix in ("/data/apps/", "pkg run "):
                        for name, args, marker, ready_key, quitting in [
                            ("edit", "/data/fixtures/edit.txt", apps.EDIT, b"x", b"\x11"),
                            ("less", "/data/fixtures/pager.txt", apps.PAGER, b"j", b"\x03"),
                            ("notes", "", apps.NOTES, b"v", b"\x03"),
                            ("sysmon", "", "1 second interval", b" ", b"\x03"),
                            ("tetris", "", apps.GAMES["tetris"], b"p", b"\x03"),
                            ("2048", "", apps.GAMES["2048"], b"r", b"\x03"),
                            ("sudoku", "", apps.GAMES["sudoku"], b"r", b"\x03"),
                        ]:
                            command = prefix + name + (f" {args}" if args else "")
                            apps.start(guest, command, marker)
                            if mode == "cooked":
                                # First paint precedes legacy READ_KEY: acknowledge an actual raw read.
                                apps.key(guest, ready_key, marker)
                                if name == "edit":
                                    contains(apps.key(guest, quitting, marker), "UNSAVED")
                            output = apps.quit_app(guest, quitting)
                            assert "exit status 137" not in output, output
                            assert free_pages(guest.command("mem")) == baseline
                        contains(guest.command(prefix + "calc 6*7"), "42\n")
                        contains(guest.command(prefix + "json /data/fixtures/value.json --check"), "valid JSON")
                        contains(guest.command(prefix + "mdview /data/fixtures/document.md"), "Title")
                    contains(guest.command("echo shell-input-restored"), "shell-input-restored\n")
                guest.halt()
                print(f"PASS published terminal: CPUs={cpus}, immutable ABI1 TUIs direct/pkg, "
                      "default raw + explicit cooked/raw compatibility, exact cleanup")
            except Exception:
                sys.stderr.write(guest.transcript.decode(errors="replace")[-24000:])
                raise
            finally:
                guest.close()
    for path, digest in originals.items():
        assert hashlib.sha256(path.read_bytes()).hexdigest() == digest


if __name__ == "__main__":
    main()
