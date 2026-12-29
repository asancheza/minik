#!/usr/bin/env python3
"""HOST checks of the actual gated RTL8139 capsule and raw DMA/PIO paths."""
import json
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parent.parent


def main():
    built = subprocess.run(
        ["cargo", "build", "--offline", "-p", "minik-abi",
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
    with tempfile.TemporaryDirectory(prefix="rtl8139-", dir=ROOT / "build") as directory:
        binary = Path(directory) / "checks"
        subprocess.run(
            ["rustc", "--test", "--edition=2021", str(ROOT / "tools/rtl8139-tests.rs"),
             "--extern", f"minik_abi={libraries[0]}", "-o", str(binary)],
            cwd=ROOT, check=True)
        subprocess.run([binary, "--nocapture"], cwd=ROOT, check=True, timeout=30)


if __name__ == "__main__":
    main()
