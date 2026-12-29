#!/usr/bin/env python3
"""Exercise the actual kernel scheduler policy with deterministic host timestamps."""
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parent.parent


def main():
    (ROOT / "build").mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="scheduler-tests-", dir=ROOT / "build") as directory:
        binary = Path(directory) / "scheduler-tests"
        subprocess.run(
            ["rustc", "--test", "--edition=2021", ROOT / "kernel/src/scheduler.rs", "-o", binary],
            cwd=ROOT, check=True,
        )
        subprocess.run([binary], cwd=ROOT, check=True)


if __name__ == "__main__":
    main()
