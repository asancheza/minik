#!/usr/bin/env python3
"""Apply original-core source gates after prepare-herdr-core.py (including native platform staging).

Keeps the original OpenRPC schema, identity types and default remote backend.
Native checks additionally need target.x86_64-minik rustflags selecting
getrandom_backend="custom"; the platform owner must supply its genuine RNG hook.
This applies source gates, not a platform implementation or a working daemon.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tomllib

ROOT = Path(__file__).resolve().parent.parent
PIN = "b7a5ad18f4c96ed49d1242d7aa43dc07abfde70e"


def replace(text, old, new):
    if text.count(old) != 1:
        raise RuntimeError(f"pinned manifest seam changed: {old}")
    return text.replace(old, new)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--stage", type=Path, required=True)
    args = parser.parse_args()
    stage = args.stage.resolve()
    if not stage.is_relative_to(ROOT / "build"):
        raise ValueError("the staged archive must be in this worktree's build directory")
    identity = json.loads((stage / ".minik-core-stage.json").read_text())
    if identity["core"] != PIN:
        raise ValueError("unexpected original core revision")
    marker = stage / ".minik-core-gates.json"
    test = stage / "crates/herdr-core/tests/local_features.rs"
    if marker.exists() or test.exists():
        raise FileExistsError("refusing to reapply or overwrite existing local gates")
    manifest = stage / "crates/herdr-core/Cargo.toml"
    text = manifest.read_text()
    text = replace(text, 'base64 = "0.22"',
                   'base64 = "0.22"\niroh-base = { version = "=1.7.0", default-features = false, features = ["key"] }')
    text = replace(text, '"dep:qrcode", ', "")
    text = replace(text, 'qrcode = { version = "0.15", default-features = false, optional = true }',
                   'qrcode = { version = "0.15", default-features = false }')
    text = replace(text, 'tokio = { version = "1", features = ["net", "process", "signal"] }',
                   'tokio = { version = "1", features = ["net", "process", "signal"] }\n'
                   'aws-lc-rs = { version = "=1.19.0", default-features = false, features = ["aws-lc-sys"] }')
    if tomllib.loads(text)["features"]["default"] != ["remote"]:
        raise ValueError("default remote behavior must remain enabled")
    patch = ROOT / "ports/herdr-native/core-local-gates.patch"
    fixture = ROOT / "ports/herdr-native/core-local-features.rs"
    fixture.read_bytes()
    # Do not let git discover the enclosing Minik worktree and reinterpret patch paths.
    env = dict(os.environ, GIT_CEILING_DIRECTORIES=str(stage.parent))
    subprocess.run(["git", "apply", "--check", str(patch)], cwd=stage, env=env, check=True)
    subprocess.run(["git", "apply", str(patch)], cwd=stage, env=env, check=True)
    manifest.write_text(text)
    shutil.copyfile(fixture, test)
    result = {
        "core": PIN,
        "source_patch_sha256": hashlib.sha256(patch.read_bytes()).hexdigest(),
        "manifest_sha256": hashlib.sha256(text.encode()).hexdigest(),
        "status": "source gates applied; native platform linking and execution not verified",
    }
    marker.write_text(json.dumps(result, indent=2) + "\n")
    print(json.dumps(result))


if __name__ == "__main__":
    main()
