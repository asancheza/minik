#!/usr/bin/env python3
"""Exercise the actual kernel scheduler policy with deterministic host timestamps."""
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parent.parent


def main():
    (ROOT / "build").mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="scheduler-tests-", dir=ROOT / "build") as directory:
        for module in ("scheduler", "job_policy"):
            binary = Path(directory) / f"{module}-tests"
            subprocess.run(
                ["rustc", "--test", "--edition=2021", ROOT / f"kernel/src/{module}.rs", "-o", binary],
                cwd=ROOT, check=True,
            )
            subprocess.run([binary], cwd=ROOT, check=True)
        binary = Path(directory) / "kernel-jobs-tests"
        subprocess.run(
            ["rustc", "--test", "--edition=2021", ROOT / "tools/kernel-jobs-tests.rs", "-o", binary],
            cwd=ROOT, check=True,
        )
        subprocess.run([binary, "--test-threads=1"], cwd=ROOT, check=True)


if __name__ == "__main__":
    main()
