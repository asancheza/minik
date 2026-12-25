#!/usr/bin/env python3
"""Check crash-build isolation and diagnostics without inducing compiler failures."""
import contextlib
import hashlib
import io
import os
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
from unittest.mock import patch

sys.dont_write_bytecode = True
ROOT = Path(__file__).resolve().parent.parent
build_iso = runpy.run_path(str(ROOT / "tools/filesystem-crash.py"))["build_iso"]


def snapshot():
    return {
        path: hashlib.sha256(path.read_bytes()).digest()
        for path in (ROOT / "build/minik.iso", ROOT / "build/iso/boot/minik")
        if path.exists()
    }


def main():
    before = snapshot()
    with tempfile.TemporaryDirectory(prefix="filesystem-build-", dir=ROOT / "build") as temporary:
        directory = Path(temporary)
        for overrides, message in (
            ({"MINIK_FS_CRASH_PHASE": "main-dirty"}, b"Filesystem crash tests require a separate ISO and ISO_ROOT"),
            ({"KERNEL_FEATURES": "guard-fault"}, b"Guard fault harness requires a separate ISO and ISO_ROOT"),
        ):
            for iso, iso_root in (
                ("build/minik.iso", str(directory / "iso-root")),
                (str(directory / "private.iso"), "build/iso"),
                ("./build/minik.iso", str(directory / "iso-root")),
                (str(directory / "private.iso"), str(ROOT / "build/iso")),
            ):
                result = subprocess.run(
                    ["make", "image", f"ISO={iso}", f"ISO_ROOT={iso_root}"],
                    cwd=ROOT, env=dict(os.environ, **overrides),
                    stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=15,
                )
                assert result.returncode != 0, "fault build accepted default output"
                assert message in result.stdout, result.stdout
        assert snapshot() == before, "guard changed default build artifacts"
        diagnostics = io.StringIO()
        failure = subprocess.CalledProcessError(73, ["make", "image"])

        def fail(command, **kwargs):
            kwargs["stdout"].write(b"compiler: concrete failure detail\n")
            assert kwargs["env"]["MINIK_FS_CRASH_PHASE"] == "main-dirty"
            assert f"ISO={directory / 'main-dirty.iso'}" in command
            assert f"ISO_ROOT={directory / 'iso-root'}" in command
            raise failure

        with patch("subprocess.run", side_effect=fail), contextlib.redirect_stderr(diagnostics):
            try:
                build_iso(directory, "main-dirty")
                raise AssertionError("failed compiler build appeared successful")
            except subprocess.CalledProcessError as error:
                assert error is failure, "original subprocess failure was replaced"
        assert "compiler: concrete failure detail\n" in diagnostics.getvalue()
        assert "Filesystem crash ISO build failed (main-dirty)" in diagnostics.getvalue()
        assert str(directory / "main-dirty-build.log") in diagnostics.getvalue()
    assert "compiler: concrete failure detail\n" in diagnostics.getvalue(), "cleanup lost failure detail"
    print("PASS: crash build default/aliased outputs rejected unchanged; flushed build diagnostics survive cleanup and original error propagates")


if __name__ == "__main__":
    main()
