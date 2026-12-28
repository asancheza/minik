#!/usr/bin/env python3
"""Exact public Apple navigation in a private copy of the composed Minik guest."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import runpy
import select
import shutil
import struct
import subprocess
import tempfile
import time

from smoke import Minik, ROOT, free_pages
from minikwm import Monitor, screenshot, send, pixel

helpers = runpy.run_path(str(ROOT / "tools/graphical-browser.py"))
key, text, glyphs, matches = (helpers[n] for n in ("key", "text", "glyphs", "matches"))
URL = "https://www.apple.com"

def apple_text_pixels(image, y):
    """Compare actual 12px native atlas pixels, not OCR or a host-rendered page."""
    font = (ROOT / "apps/assets/mono-gray.bin").read_bytes()
    for column, character in enumerate("Apple"):
        for dy in range(15):
            for dx in range(8):
                at = 4750 + (ord(character) - 32) * 120 + dy * 8 + dx
                alpha = ((font[at // 2] >> 4) if at % 2 == 0 else font[at // 2] & 15) * 17
                expected = tuple((255 * (255 - alpha) + fg * alpha + 127) // 255
                                 for fg in (21, 52, 72))
                if pixel(image, 116 + column * 8 + dx, y + dy) != expected:
                    return False
    return True

def install_candidate(disk, binary, root):
    """Only add a distinct executable to this run's new, stopped private copy."""
    from minikfs5 import (validate, layout, read_sector, write_sector, checksum,
                         seal, record, INODES, PAYLOAD)
    assert disk == root / "private-desktop.img"
    stripped = root / "applewm.elf"
    subprocess.run(["x86_64-linux-gnu-objcopy", "--strip-all", binary, stripped], check=True)
    payload = stripped.read_bytes()
    from stage_user import verify
    verify(binary.read_bytes(), payload)
    with disk.open("r+b") as image:
        records = validate(image)
        h = read_sector(image, 0)
        nodes = struct.unpack_from("<I", h, 20)[0]
        _, bitmap, data, blocks = layout(disk.stat().st_size, nodes)
        assert all(n[2] != b"applewm" for n in records.values())
        index = next(i for i in range(1, nodes) if i not in records)
        image.seek(bitmap * 512)
        allocated = bytearray(image.read(((blocks + 4095) // 4096) * 512))
        count = (len(payload) + PAYLOAD - 1) // PAYLOAD
        free = [i for i in range(1, blocks + 1)
                if not allocated[(i - 1) // 8] & (1 << ((i - 1) % 8))][:count]
        assert len(free) == count
        for ordinal, id_ in enumerate(free):
            contents = payload[ordinal * PAYLOAD:(ordinal + 1) * PAYLOAD].ljust(PAYLOAD, b"\0")
            extent = bytearray(512)
            extent[:8] = b"MINIKB05"
            struct.pack_into("<3I", extent, 8,
                             free[ordinal + 1] if ordinal + 1 < count else 0, index, ordinal)
            struct.pack_into("<Q", extent, 24, checksum(contents))
            write_sector(image, data + (id_ - 1) * 8, seal(extent))
            image.write(contents)
            allocated[(id_ - 1) // 8] |= 1 << ((id_ - 1) % 8)
        write_sector(image, INODES + index, record(1, 0, b"applewm", len(payload), free[0], free[-1]))
        image.seek(bitmap * 512)
        image.write(allocated)
        h = bytearray(h)
        struct.pack_into("<Q", h, 32, struct.unpack_from("<Q", h, 32)[0] + 1)
        write_sector(image, 0, seal(h))
        image.flush()
        validate(image)
    return stripped


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", required=True, type=Path)
    parser.add_argument("--disk", required=True, type=Path)
    parser.add_argument("--label", required=True)
    parser.add_argument("--evidence", required=True, type=Path)
    parser.add_argument("--cpus", type=int, choices=(2, 4), default=2)
    parser.add_argument("--source-sha", required=True, help="host checkout commit; host gitdir need not be mounted")
    parser.add_argument("--source-dirty", action="store_true")
    parser.add_argument("--binary", type=Path, help="candidate ELF, installed only into the new private copy")
    parser.add_argument("--require-content", action="store_true")
    parser.add_argument("--exercise", action="store_true",
                        help="physical text scroll/restore, real reload/cancel/retry, exit during reload")
    args = parser.parse_args()
    args.evidence.mkdir(parents=True, exist_ok=True)
    root = Path(tempfile.mkdtemp(prefix=f"apple-{args.label}-{args.cpus}-", dir=args.evidence)).resolve()
    disk = root / "private-desktop.img"
    shutil.copyfile(args.disk, disk)
    candidate = install_candidate(disk, args.binary.resolve(), root) if args.binary else None
    source_hash = hashlib.sha256(args.disk.read_bytes()).hexdigest()
    guest = None
    qmp = None
    result = {"url": URL, "label": args.label, "cpus": args.cpus, "ram_mib": 128,
              "network": "RTL8139 QEMU user NAT", "source_disk_sha256": source_hash,
              "iso_sha256": hashlib.sha256(args.iso.read_bytes()).hexdigest(),
              "captures": []}
    result["source_sha"] = args.source_sha
    result["source_dirty"] = args.source_dirty
    if candidate:
        result["elf_sha256"] = hashlib.sha256(args.binary.read_bytes()).hexdigest()
        result["stripped_elf_sha256"] = hashlib.sha256(candidate.read_bytes()).hexdigest()
    result["initial_private_disk_sha256"] = hashlib.sha256(disk.read_bytes()).hexdigest()

    def drain():
        if guest is None:
            return
        for _ in range(32):
            if not select.select([guest.process.stdout], [], [], 0.01)[0]:
                break
            data = os.read(guest.process.stdout.fileno(), 8192)
            if not data:
                break
            guest.transcript.extend(data)
            guest.pending.extend(data)

    try:
        guest = Minik(iso=args.iso.resolve(), disk=disk, cpus=args.cpus,
                      qmp=root / "qmp.sock",
                      capture=str(root.relative_to(ROOT / "build") / "network.pcap"))
        # The frozen companion boots its own desktop. Restart only this private
        # process in Browser mode, preserving the exact frozen ELF and assets.
        guest.until("(ESC exits)", timeout=150)
        qmp = Monitor(root / "qmp.sock")
        key(qmp, "f10")
        guest.until("minik> ", timeout=60)
        result["baseline_memory"] = guest.command("mem", timeout=30)
        executable = "/data/applewm" if candidate else "/data/minikwm"
        send(guest, f"{executable} browser --desktop-profile --trace")
        guest.until("browser: ready", timeout=120)
        key(qmp, "ctrl", "l")
        text(qmp, URL)
        start = time.monotonic()
        offset = len(guest.transcript)
        key(qmp, "ret")
        schedule = [0.25, 1, 2, 4, 8, 16, 30, 45, 60, 90]
        completed = None
        first_preview = None
        first_preview_paint = None
        while time.monotonic() - start < 95:
            drain()
            elapsed = time.monotonic() - start
            current = guest.transcript[offset:].decode(errors="replace")
            if first_preview is None and "browser: HTML preview HTTP=200" in current:
                first_preview = elapsed
                result["html_preview_seconds"] = elapsed
            states = re.findall(r"browser: state HTTP=(\d+).*?edit=false status=([^\r\n]*)", current)
            if states and completed is None:
                completed = elapsed
                result["worker_completion_seconds"] = completed
                result["final_state"] = states[-1]
                schedule = [elapsed, elapsed + 0.5, elapsed + 1, elapsed + 2, elapsed + 4]
            if schedule and elapsed >= schedule[0]:
                schedule.pop(0)
                filename = root / f"frame-{elapsed:06.2f}.ppm"
                shot = screenshot(qmp, filename)
                published = matches(shot, "HTTP", 112, 674, glyphs())
                preview_pixels = matches(shot, "HTTP 200", 116, 268, glyphs(), bg=(255, 255, 255))
                fallback_pixels = matches(shot, "HTTP 200", 116, 176, glyphs(), bg=(255, 255, 255))
                content_pixels = ((preview_pixels and apple_text_pixels(shot, 296))
                                  or (fallback_pixels and apple_text_pixels(shot, 204)))
                if first_preview_paint is None and content_pixels:
                    first_preview_paint = elapsed
                    result["first_preview_paint_seconds"] = elapsed
                result["captures"].append({"seconds": elapsed, "file": filename.with_suffix(".png").name,
                                           "png_sha256": hashlib.sha256(filename.with_suffix(".png").read_bytes()).hexdigest(),
                                           "ppm_sha256": hashlib.sha256(filename.read_bytes()).hexdigest(),
                                           "published_page_footer": published,
                                           "preview_header_pixels": preview_pixels,
                                           "fallback_header_pixels": fallback_pixels,
                                           "actual_apple_text_pixels": content_pixels})
                if published and completed is not None:
                    result["first_published_paint_seconds"] = elapsed
                    break
            if completed is not None and time.monotonic() - start > completed + 5:
                break
            time.sleep(0.05)
        result["observed_seconds"] = time.monotonic() - start
        current = guest.transcript[offset:].decode(errors="replace")
        result["stage_records"] = [
            {"stage": stage, "host": host, "guest_ms": int(ms)}
            for stage, host, ms in re.findall(r"request: stage=([A-Z /]+) host=(\S+) ms=(\d+)", current)]
        result["phase_records"] = [
            {"phase": phase, "guest_ms": int(ms)}
            for phase, ms in re.findall(r"request: phase=([A-Z /]+) ms=(\d+)", current)]
        result["errors"] = [line for line in current.splitlines()
                            if any(word in line for word in ("ERROR", "failed", "error", "panic"))]
        if args.exercise:
            assert completed is not None
            def body(image):
                return bytes(component for y in range(204, 600) for x in range(116, 760)
                             for component in pixel(image, x, y))
            before = screenshot(qmp, root / "scroll-before.ppm")
            key(qmp, "pgdn")
            time.sleep(0.7)
            scrolled = screenshot(qmp, root / "scroll-down.ppm")
            assert body(before) != body(scrolled), "physical PageDown changed no page text pixels"
            key(qmp, "pgup")
            time.sleep(0.7)
            restored = screenshot(qmp, root / "scroll-restored.ppm")
            assert body(before) == body(restored), "PageUp failed to restore exact source text pixels"
            guest.pending.clear()
            key(qmp, "r")
            guest.until("request: stage=TLS", timeout=30)
            cancelled = time.monotonic()
            key(qmp, "esc")
            guest.until("browser: cancelled worker retired", timeout=10)
            result["escape_retirement_seconds"] = time.monotonic() - cancelled
            assert result["escape_retirement_seconds"] < 5
            limit = time.monotonic() + 6
            while True:
                shot = screenshot(qmp, root / "reload-cancelled.ppm")
                if matches(shot, "CANCELLED", 112, 624, glyphs(), fg=(176, 0, 0)):
                    break
                assert time.monotonic() < limit, "no native cancellation diagnostic"
                time.sleep(0.1)
            guest.pending.clear()
            key(qmp, "ctrl", "l")
            text(qmp, URL)
            key(qmp, "ret")
            guest.until("browser: HTML preview HTTP=200", timeout=30)
            limit = time.monotonic() + 6
            while True:
                shot = screenshot(qmp, root / "retry-real-apple.ppm")
                if apple_text_pixels(shot, 296):
                    break
                assert time.monotonic() < limit, "retry did not show actual Apple text"
                time.sleep(0.1)
            result["physical_scroll_restore_reload_cancel_retry"] = True
            result["close_during_real_apple_resource_load"] = True
        key(qmp, "f10")
        guest.until("minik> ", timeout=60)
        result["final_memory"] = guest.command("mem", timeout=30)
        result["baseline_free_pages"] = free_pages(result["baseline_memory"])
        result["final_free_pages"] = free_pages(result["final_memory"])
        assert result["baseline_free_pages"] == result["final_free_pages"], "page leak after Browser exit"
        guest.halt()
        assert hashlib.sha256(args.disk.read_bytes()).hexdigest() == source_hash
        if args.require_content:
            assert first_preview is not None, "no genuine HTML preview published"
            assert first_preview_paint is not None, "no actual framebuffer preview glyphs"
            assert first_preview_paint < 10, "no early readable preview in framebuffer"
            assert completed is not None and completed < 40, "owned load did not retire near the 30s budget"
        result["outcome"] = "passed native content/budget checks" if args.require_content else "observation only"
        (root / "evidence.json").write_text(json.dumps(result, indent=2) + "\n")
        print(f"Recorded exact native Apple navigation: {root}", flush=True)
    finally:
        drain()
        if guest is not None:
            (root / "serial.log").write_bytes(guest.transcript)
        (root / "partial-evidence.json").write_text(json.dumps(result, indent=2) + "\n")
        if qmp:
            qmp.socket.close()
        if guest is not None:
            guest.close()


if __name__ == "__main__":
    main()
