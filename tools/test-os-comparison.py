#!/usr/bin/env python3
"""Check evidence parsing and serial output verification without booting guests."""
import importlib.util
from pathlib import Path
import subprocess
import tempfile
import unittest

spec = importlib.util.spec_from_file_location(
    "comparison", Path(__file__).with_name("os-comparison.py"))
comparison = importlib.util.module_from_spec(spec)
spec.loader.exec_module(comparison)


class Evidence(unittest.TestCase):
    def test_initramfs_overlay_roundtrip_and_missing_file(self):
        data = b"ttyS0::respawn:/sbin/getty 115200 ttyS0\n"
        archive = comparison.newc("etc/inittab", data, 1)
        archive += comparison.newc("TRAILER!!!", b"", 2)
        self.assertEqual(comparison.archive_file(archive, "etc/inittab"), data)
        with self.assertRaisesRegex(ValueError, "Missing"):
            comparison.archive_file(archive, "missing")
        with self.assertRaisesRegex(ValueError, "Expected"):
            comparison.archive_file(b"x" * 110, "etc/inittab")

    def test_serial_echo_cannot_satisfy_verified_output(self):
        process = subprocess.Popen(
            ["python3", "-c", "print('shell> echo BENCH_READY', flush=True)"],
            stdout=subprocess.PIPE, bufsize=0)
        try:
            with self.assertRaises(RuntimeError):
                comparison.wait_output(process, bytearray(), r"^BENCH_READY$", 2)
        finally:
            process.wait(timeout=2)
            process.stdout.close()

    def test_real_output_accepts_crlf_and_chunked_serial(self):
        process = subprocess.Popen(
            ["python3", "-c",
             "import os,time; os.write(1,b'echo BENCH_READY\\r\\nBENCH_'); "
             "time.sleep(.02); os.write(1,b'READY\\r\\n')"],
            stdout=subprocess.PIPE, bufsize=0)
        transcript = bytearray()
        try:
            text = comparison.wait_output(process, transcript, r"^BENCH_READY$", 2)
            self.assertIn("\nBENCH_READY\n", text)
            self.assertIn(b"\r\n", transcript)
        finally:
            process.wait(timeout=2)
            process.stdout.close()

    def test_p95_uses_nearest_rank_not_interpolated_percentile(self):
        result = comparison.summary([7, 1, 4, 2, 6, 3, 5])
        self.assertEqual(result["median"], 4)
        self.assertEqual(result["p95"], 7)

    def test_home_rejects_partial_or_failed_comparisons(self):
        with self.assertRaisesRegex(ValueError, "all three"):
            comparison.render_home({"results": {"minik": {}}})
        with self.assertRaisesRegex(ValueError, "incomplete"):
            comparison.render_home({"results": {
                name: {"samples": [{"status": "failed"}]}
                for name in ("minik", "alpine", "core")}})

    def test_fatal_guest_boot_is_reported_without_waiting_for_timeout(self):
        process = subprocess.Popen(
            ["python3", "-c", "print('Kernel panic - not syncing: out of memory', flush=True)"],
            stdout=subprocess.PIPE, bufsize=0)
        try:
            with self.assertRaisesRegex(RuntimeError, "Kernel panic"):
                comparison.wait_output(process, bytearray(), r"login: ", 2)
        finally:
            process.wait(timeout=2)
            process.stdout.close()

    def test_captured_evidence_survives_reused_log_names(self):
        with tempfile.TemporaryDirectory() as directory:
            log = Path(directory) / "sample.log"
            log.write_text("original measurement")
            sample = {"log": str(log)}
            report = {"results": {"minik": {"samples": [sample], "ram_probes": []}}}
            comparison.capture_transcripts(report)
            log.write_text("new measurement")
            comparison.capture_transcripts(report)
            self.assertEqual(sample["serial_transcript"], "original measurement")


if __name__ == "__main__":
    unittest.main()
