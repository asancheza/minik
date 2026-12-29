#!/usr/bin/env python3
"""Host checks of the actual kernel graphical console and native PTY transport."""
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
    artifacts = [Path(name) for line in built.stdout.splitlines()
                 for message in [json.loads(line)]
                 if message.get("reason") == "compiler-artifact"
                 and message["target"]["name"] == "minik_abi"
                 for name in message["filenames"] if name.endswith(".rlib")]
    assert len(artifacts) == 1
    with tempfile.TemporaryDirectory(prefix="console-", dir=ROOT / "build") as directory:
        source = Path(directory) / "checks.rs"
        source.write_text(
            "#![allow(dead_code)]\n"
            "mod serial { pub fn write(_: &[u8]) {} }\n"
            "mod process { pub fn terminal_cooked() -> bool { false }"
            " pub fn graphical_cooked() -> bool { false }"
            " pub fn console_input() -> bool { true }"
            " pub fn identity() -> minik_abi::Identity { crate::access::ROOT }"
            " pub fn jailed() -> bool { false } }\n"
            f'#[path = "{ROOT / "kernel/src/access.rs"}"] mod access;\n'
            f'#[path = "{ROOT / "kernel/src/console.rs"}"] mod console;\n'
            f'#[path = "{ROOT / "kernel/src/pty.rs"}"] mod pty;\n'
            f'#[path = "{ROOT / "kernel/src/graphical_console.rs"}"] mod graphical_console;\n')
        binary = Path(directory) / "checks"
        subprocess.run(["rustc", "--test", "--edition=2021", str(source),
                        "--extern", f"minik_abi={artifacts[0]}", "-o", str(binary)],
                       cwd=ROOT, check=True)
        discovered = subprocess.check_output([str(binary), "--list"], text=True)
        for name in ("queue_partial_wraparound_and_backpressure", "owner_reset_and_isolated_transport"):
            assert f"graphical_console::tests::{name}: test" in discovered, f"missing console test: {name}"
        subprocess.run([str(binary), "--test-threads=1"], check=True)


if __name__ == "__main__":
    main()
