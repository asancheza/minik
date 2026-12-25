#!/usr/bin/env python3
"""Run actual HTTP streaming code with host-only transport fixtures, no guest claims."""
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parent.parent

with tempfile.TemporaryDirectory(prefix="pkg-stream-") as directory:
    binary = Path(directory) / "checks"
    subprocess.run(["rustc", "--test", "--edition=2021",
                    str(ROOT / "tools/pkg-stream-host.rs"), "-o", str(binary)],
                   cwd=ROOT, check=True)
    subprocess.run([str(binary), "--test-threads=1"], check=True)
