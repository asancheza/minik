#!/usr/bin/env python3
"""Host-test the actual shared ASCII renderer; networking is guest-only."""
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parent.parent


def main():
    (ROOT / "build").mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="browser-text-", dir=ROOT / "build") as directory:
        source = Path(directory) / "checks.rs"
        source.write_text(
            "#![allow(dead_code)]\npub use std::println;\n"
            f'#[path = "{ROOT / "user/src/buffer.rs"}"] mod buffer;\n'
            # Plain text never constructs or resolves a URL. Real URL/HTML/link
            # behavior is proved separately through the guest's original HTTP client.
            "mod http {\n"
            " pub struct Url;\n"
            " impl Url { pub fn resolve(&self, _: &str) -> Result<Self, &'static str> "
            "{ panic!(\"guest-only URL resolution\") } }\n"
            " impl core::fmt::Display for Url {\n"
            "  fn fmt(&self, _: &mut core::fmt::Formatter<'_>) -> core::fmt::Result "
            "{ panic!(\"guest-only URL formatting\") }\n"
            " }\n}\n"
            f'#[path = "{ROOT / "user/src/html.rs"}"] mod html;\n')
        binary = Path(directory) / "checks"
        subprocess.run(["rustc", "--test", "--edition=2021", str(source),
                        "-o", str(binary)], cwd=ROOT, check=True)
        subprocess.run([str(binary)], check=True)


if __name__ == "__main__":
    main()
