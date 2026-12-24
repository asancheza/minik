#!/usr/bin/env python3
"""Test the actual pure kernel quota module with deterministic CPU timestamps."""
import json
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parent.parent


def main():
    (ROOT / "build").mkdir(exist_ok=True)
    built = subprocess.run(
        ["cargo", "build", "--offline", "-p", "minik-abi",
         "--config", 'profile.dev.panic="unwind"', "--message-format=json"],
        cwd=ROOT, check=True, stdout=subprocess.PIPE, text=True,
    )
    artifacts = [
        Path(name)
        for line in built.stdout.splitlines()
        for message in [json.loads(line)]
        if message.get("reason") == "compiler-artifact"
        and message["target"]["name"] == "minik_abi"
        for name in message["filenames"] if name.endswith(".rlib")
    ]
    if len(artifacts) != 1:
        raise RuntimeError(f"expected exactly one ABI library artifact, got {artifacts}")
    with tempfile.TemporaryDirectory(prefix="groups-tests-", dir=ROOT / "build") as directory:
        binary = Path(directory) / "groups-tests"
        subprocess.run(
            ["rustc", "--test", "--edition=2021", "-A", "static-mut-refs",
             ROOT / "kernel/src/groups.rs", "--extern", f"minik_abi={artifacts[0]}",
             "-o", binary],
            cwd=ROOT, check=True,
        )
        subprocess.run([binary, "--test-threads=1"], cwd=ROOT, check=True)


if __name__ == "__main__":
    main()
