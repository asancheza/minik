#!/usr/bin/env python3
"""Build ordinary static Linux x86_64 ELFs using the existing GNU toolchain."""
import argparse
from pathlib import Path
import subprocess

ROOT = Path(__file__).resolve().parent.parent


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, default=ROOT / "build/linux")
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    cases = (
        ("hello", "linux-hello.S", []),
        ("seven", "linux-hello.S", ["-DLINUX_SEVEN"]),
        ("repeat", "linux-hello.S", ["-DLINUX_REPEAT"]),
        ("copy", "linux-hello.S", ["-DLINUX_COPY"]),
        ("widecopy", "linux-hello.S", ["-DLINUX_COPY", "-DLINUX_WIDEFD"]),
        ("isolation", "linux-hello.S", ["-DLINUX_ISOLATION"]),
        ("probe", "linux-probe.S", []),
    )
    for name, source, defines in cases:
        subprocess.run(
            ["x86_64-linux-gnu-gcc", "-nostdlib", "-static", "-no-pie",
             "-Wl,--build-id=none,-z,noexecstack", *defines,
             str(ROOT / "user/examples" / source), "-o", str(args.output / name)],
            check=True,
        )


if __name__ == "__main__":
    main()
