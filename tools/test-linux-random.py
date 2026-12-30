#!/usr/bin/env python3
"""Syscall transfer/cancellation checks; not entropy-source or RNG quality tests."""
import json
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parent.parent


def main():
    built = subprocess.run(
        ["cargo", "build", "--offline", "--locked", "-p", "minik-abi",
         "--config", 'profile.dev.panic="unwind"', "--message-format=json"],
        cwd=ROOT, check=True, stdout=subprocess.PIPE, text=True)
    libraries = [
        Path(name)
        for line in built.stdout.splitlines()
        for record in [json.loads(line)]
        if record.get("reason") == "compiler-artifact" and record["target"]["name"] == "minik_abi"
        for name in record["filenames"] if name.endswith(".rlib")
    ]
    assert len(libraries) == 1, libraries
    (ROOT / "build").mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="linux-random-", dir=ROOT / "build") as directory:
        binary = Path(directory) / "checks"
        subprocess.run(
            ["rustc", "--test", "--edition=2021", str(ROOT / "tools/linux-random-unit.rs"),
             "--extern", f"minik_abi={libraries[0]}", "-o", str(binary)],
            cwd=ROOT, check=True)
        subprocess.run([binary, "--test-threads=1"], cwd=ROOT, check=True, timeout=30)


if __name__ == "__main__":
    main()
