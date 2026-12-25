#!/usr/bin/env python3
"""Exercise optional PID 1 startup using only disposable, stopped image copies."""
import argparse
import json
from pathlib import Path
import runpy
import shutil
import tempfile

from smoke import Minik, contains

upgrade = runpy.run_path(str(Path(__file__).with_name("upgrade-image.py")))["upgrade"]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", type=Path, required=True)
    parser.add_argument("--source", type=Path, required=True)
    parser.add_argument("--source-stopped", action="store_true", required=True)
    parser.add_argument("--evidence", type=Path, required=True)
    args = parser.parse_args()
    args.evidence.mkdir(parents=True, exist_ok=True)
    root = Path(tempfile.mkdtemp(prefix="startup-", dir=args.evidence)).resolve()
    cases = [
        ("absent", None, "init: pid 1 ready; launching /bin/sh"),
        ("quoted-program", b"'/bin/echo' startup-from-config\n",
         "init: startup exited (0); console recovery /bin/sh"),
        ("oversized", b"/bin/echo " + b"x" * 247, "init: startup failed:"),
        ("invalid-utf8", b"/bin/echo \xff", "init: startup failed:"),
        ("empty", b" \n", "init: startup failed:"),
        ("relative-program", b"echo startup-from-config", "init: startup failed:"),
        ("bad-quote", b"/bin/echo 'unterminated", "init: startup failed:"),
        ("multiline", b"/bin/echo one\n/bin/echo two", "init: startup failed:"),
        ("missing-program", b"/bin/nonexistent-startup", "init: startup failed:"),
    ]
    results = {}
    for name, command, expected in cases:
        disk = root / f"{name}.img"
        if command is None:
            shutil.copyfile(args.source, disk)
        else:
            config = root / f"{name}.startup"
            config.write_bytes(command)
            upgrade(args.source, disk, version=4,
                    additions=[f"/data/desktop-startup={config}"])
        guest = Minik(iso=args.iso, disk=disk, network=False, cpus=2)
        try:
            boot = guest.until("minik> ", timeout=90)
            contains(boot, expected)
            if name == "quoted-program":
                contains(boot, "\nstartup-from-config\n")
            if "failed" in expected:
                contains(boot, "console recovery /bin/sh")
            contains(guest.command("echo recovery-is-interactive"),
                     "recovery-is-interactive")
            guest.halt()
            results[name] = "native boot and interactive shell recovery passed"
        finally:
            (root / f"{name}.log").write_bytes(guest.transcript)
            guest.close()
    (root / "results.json").write_text(json.dumps(results, indent=2) + "\n")
    print(json.dumps({"evidence": str(root), "results": results}, indent=2))


if __name__ == "__main__":
    main()
