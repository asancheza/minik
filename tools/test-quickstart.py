#!/usr/bin/env python3
"""Exercise the public launcher without downloads, package installation or a VM."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parent.parent


class QuickstartTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory(prefix="minik-quickstart-")
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name)
        self.bin = self.root / "bin"
        self.bin.mkdir()
        self.home = self.root / "home with spaces,comma"
        self.home.mkdir()
        self.env = dict(os.environ, PATH=str(self.bin), HOME=str(self.home),
                        XDG_CACHE_HOME=str(self.home / ".cache"), DISPLAY=":0",
                        TEST_OS="Linux", TEST_ARCH="x86_64",
                        TEST_ROOT=str(self.root), TEST_QEMU_EXIT="33")
        for name in ("grep", "mkdir", "mktemp", "rm", "mv", "cp"):
            (self.bin / name).symlink_to(shutil.which(name))
        checksum = shutil.which("sha256sum") or shutil.which("shasum")
        (self.bin / Path(checksum).name).symlink_to(checksum)
        self.write_tool("uname", '#!/bin/sh\ncase "$1" in -s) printf "%s\\n" "$TEST_OS";; -m) printf "%s\\n" "$TEST_ARCH";; esac\n')
        self.write_tool("curl", f"""#!{sys.executable}
import json, os, pathlib, sys
root = pathlib.Path(os.environ["TEST_ROOT"])
args = sys.argv[1:]
if os.environ.get("TEST_DOWNLOAD_FAIL"):
    sys.exit(22)
url = args[-1]
assert url.startswith("https://github.com/asancheza/minik/releases/download/desktop-preview-20261230-a1baa12/")
with (root / "downloads.jsonl").open("a") as log:
    log.write(json.dumps(url) + "\\n")
data = b"fixture-data" if url.endswith("-data.img") else b"fixture-iso"
if os.environ.get("TEST_CORRUPT"):
    data = b"bad download"
pathlib.Path(args[args.index("--output") + 1]).write_bytes(data)
""")
        self.write_tool("qemu-system-x86_64", f"""#!{sys.executable}
import json, os, pathlib, sys
if sys.argv[1:] == ["-display", "help"]:
    print("Available display backend types:\\ncocoa\\ngtk")
    sys.exit(0)
if sys.argv[1:] == ["-audiodev", "help"]:
    print("Available audio drivers:\\n" + os.environ.get("TEST_AUDIO_DRIVERS", "none\\ncoreaudio\\npa\\npipewire\\nalsa"))
    sys.exit(int(os.environ.get("TEST_AUDIO_QUERY_EXIT", "0")))
root = pathlib.Path(os.environ["TEST_ROOT"])
with (root / "qemu.jsonl").open("a") as log:
    log.write(json.dumps({{"args": sys.argv[1:], "cwd": str(pathlib.Path.cwd()), "data": pathlib.Path("data.img").read_text()}}) + "\\n")
pathlib.Path("data.img").write_text("private guest changes")
sys.exit(int(os.environ["TEST_QEMU_EXIT"]))
""")
        source = (ROOT / "docs/run.sh").read_text()
        source = source.replace(
            "83bd65ff2ac29c6b553bbcfc193dad52755bf36143fd561bd892c703b2d23d5a",
            hashlib.sha256(b"fixture-iso").hexdigest(),
        ).replace(
            "cfc240c7b81da15204a8322b4d9572c9af83f32060ad7ec2c4a997e1620541bf",
            hashlib.sha256(b"fixture-data").hexdigest(),
        )
        self.launcher = self.root / "run.sh"
        self.launcher.write_text(source)

    def write_tool(self, name, source):
        path = self.bin / name
        path.write_text(source)
        path.chmod(0o755)

    def run_launcher(self, **environment):
        return subprocess.run(["/bin/sh", str(self.launcher)],
                              env=dict(self.env, **environment), text=True,
                              capture_output=True, timeout=15)

    def records(self, name):
        return [json.loads(line) for line in (self.root / name).read_text().splitlines()]

    def test_linux_reuses_verified_downloads_but_never_a_live_disk(self):
        for _ in range(2):
            result = self.run_launcher()
            self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(len(self.records("downloads.jsonl")), 2)
        runs = self.records("qemu.jsonl")
        self.assertEqual(len(runs), 2)
        self.assertNotEqual(runs[0]["cwd"], runs[1]["cwd"])
        for run in runs:
            self.assertEqual(run["data"], "fixture-data")
            self.assertEqual(Path(run["cwd"], "data.img").read_text(), "private guest changes")
            args = run["args"]
            self.assertEqual(args[args.index("-display") + 1], "gtk,zoom-to-fit=on")
            self.assertNotIn("-full-screen", args)
            self.assertEqual(args[args.index("-audiodev") + 1],
                             "pa,id=minikaudio,in.voices=0,out.frequency=48000,out.channels=2,out.format=s16")
            self.assertIn("AC97,audiodev=minikaudio", args)
            self.assertNotIn("-nic", args)
            self.assertEqual(args[args.index("-netdev") + 1], "user,id=net0")
            self.assertIn("rtl8139,netdev=net0", args)
            self.assertFalse(any("hostfwd=" in arg for arg in args))
            self.assertIn("Network: QEMU NAT", result.stdout)
            self.assertIn("file=data.img,format=raw,if=none,id=data,cache=writeback", args)

    def test_apple_silicon_selects_cocoa_and_x86_software_emulation(self):
        result = self.run_launcher(TEST_OS="Darwin", TEST_ARCH="arm64")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("macOS (arm64)", result.stdout)
        args = self.records("qemu.jsonl")[0]["args"]
        self.assertEqual(args[args.index("-display") + 1], "cocoa,zoom-to-fit=on")
        self.assertNotIn("-full-screen", args)
        self.assertEqual(args[args.index("-audiodev") + 1],
                         "coreaudio,id=minikaudio,in.voices=0,out.frequency=48000,out.channels=2,out.format=s16")
        self.assertIn("AC97,audiodev=minikaudio", args)
        self.assertEqual(args[args.index("-netdev") + 1], "user,id=net0")
        self.assertIn("rtl8139,netdev=net0", args)
        self.assertFalse(any("hostfwd=" in arg for arg in args))
        self.assertIn("pc,accel=tcg", args)
        self.assertIn("qemu64,+nx,+rdrand", args)

    def test_linux_selects_an_available_host_playback_backend(self):
        for driver in ("pipewire", "alsa"):
            with self.subTest(driver=driver):
                result = self.run_launcher(TEST_AUDIO_DRIVERS="none\n" + driver)
                self.assertEqual(result.returncode, 0, result.stderr)
                args = self.records("qemu.jsonl")[-1]["args"]
                self.assertTrue(args[args.index("-audiodev") + 1].startswith(driver + ","))

    def test_missing_or_unqueryable_audio_is_reported_before_downloading(self):
        for environment, message in (
            ({"TEST_AUDIO_DRIVERS": "none\nwav"}, "host audio playback backend"),
            ({"TEST_OS": "Darwin", "TEST_AUDIO_DRIVERS": "none\npa"}, "host audio playback backend"),
            ({"TEST_AUDIO_QUERY_EXIT": "1"}, "Could not query"),
        ):
            with self.subTest(environment=environment):
                result = self.run_launcher(**environment)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn(message, result.stderr)
                self.assertFalse((self.root / "downloads.jsonl").exists())
                self.assertFalse((self.root / "qemu.jsonl").exists())

    def test_missing_qemu_explains_installation_before_downloading(self):
        (self.bin / "qemu-system-x86_64").unlink()
        result = self.run_launcher(TEST_OS="Darwin")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("brew install qemu", result.stderr)
        self.assertFalse((self.root / "downloads.jsonl").exists())

    def test_corrupt_download_is_not_cached_or_booted(self):
        result = self.run_launcher(TEST_CORRUPT="1")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("Checksum mismatch", result.stderr)
        self.assertFalse((self.root / "qemu.jsonl").exists())
        self.assertFalse(list(self.home.rglob(".download.*")))
        self.assertFalse(list(self.home.rglob("*.iso")))

    def test_corrupt_cached_iso_is_not_silently_replaced(self):
        self.assertEqual(self.run_launcher().returncode, 0)
        iso = next(self.home.rglob("*.iso"))
        iso.write_text("corrupt cached ISO")
        result = self.run_launcher()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("Checksum mismatch", result.stderr)
        self.assertEqual(len(self.records("downloads.jsonl")), 2)
        self.assertEqual(len(self.records("qemu.jsonl")), 1)

    def test_failed_download_is_reported_and_partial_file_removed(self):
        result = self.run_launcher(TEST_DOWNLOAD_FAIL="1")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("Download failed", result.stderr)
        self.assertFalse((self.root / "qemu.jsonl").exists())
        self.assertFalse(list(self.home.rglob(".download.*")))

    def test_qemu_failure_is_reported_instead_of_a_success_exit(self):
        result = self.run_launcher(TEST_QEMU_EXIT="1")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("QEMU exited with status 1", result.stderr)


if __name__ == "__main__":
    unittest.main()
