#!/usr/bin/env python3
"""Host tests for the actual bounded archive/path rules (no guest syscalls)."""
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
        cwd=ROOT, check=True, stdout=subprocess.PIPE, text=True)
    artifacts = [
        Path(name) for line in built.stdout.splitlines()
        for message in [json.loads(line)]
        if message.get("reason") == "compiler-artifact"
        and message["target"]["name"] == "minik_abi"
        for name in message["filenames"] if name.endswith(".rlib")]
    if len(artifacts) != 1:
        raise RuntimeError(f"expected one ABI library, got {artifacts}")
    with tempfile.TemporaryDirectory(prefix="filetools-rules-", dir=ROOT / "build") as directory:
        source = Path(directory) / "rules.rs"
        source.write_text(
            "pub use minik_abi::*;\n"
            "pub type Result<T> = core::result::Result<T, i64>;\n"
            f'#[path = "{ROOT / "user/src/filetools.rs"}"] mod filetools;\n')
        binary = Path(directory) / "rules"
        subprocess.run(
            ["rustc", "--test", "--edition=2021", str(source),
             "--extern", f"minik_abi={artifacts[0]}", "-o", str(binary)],
            cwd=ROOT, check=True)
        subprocess.run([str(binary)], check=True)


if __name__ == "__main__":
    main()
