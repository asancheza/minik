#!/usr/bin/env python3
"""Measure real guest codec/RGB/copy/display phases; never render video on the host."""
import argparse
import json
from pathlib import Path
import re
import shutil
import subprocess
import time

from smoke import Minik, ROOT, free_pages
from minikwm import provision, upgrade


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", type=Path, required=True)
    parser.add_argument("--clip", type=Path, required=True)
    parser.add_argument("--fast-clip", type=Path, required=True)
    parser.add_argument("--cpus", type=int, choices=(2, 4), required=True)
    parser.add_argument("--evidence", type=Path, required=True)
    args = parser.parse_args()
    root = args.evidence
    root.mkdir(parents=True, exist_ok=True)
    iso, blank, disk = root / "media.iso", root / "blank.img", root / "media.img"
    if disk.exists():
        raise RuntimeError("Choose a new explicit private evidence directory")
    shutil.copyfile(args.iso, iso)
    binary = root / "mediaprobe"
    subprocess.run(["x86_64-linux-gnu-objcopy", "--strip-all",
                    ROOT / "target/x86_64-unknown-none/release/mediaprobe", binary], check=True)
    assert binary.stat().st_size < 1024 * 1024
    provision(blank)
    guest = Minik(iso=iso, disk=blank, network=False, cpus=args.cpus)
    try:
        guest.until("minik> ", timeout=90)
        guest.halt()
    finally:
        (root / "format.log").write_bytes(guest.transcript)
        guest.close()
    upgrade(blank, disk, additions=[
        f"/data/mediaprobe={binary}", f"/data/earth.mpg={args.clip}",
        f"/data/fast.mpg={args.fast_clip}",
        f"/data/PL-MPEG-NOTICE={ROOT / 'apps/media/NOTICE'}"])
    guest = Minik(iso=iso, disk=disk, network=False, cpus=args.cpus)
    results = []
    try:
        guest.until("minik> ", timeout=90)
        before = free_pages(guest.command("mem"))
        for clip in ("earth", "fast"):
            for mode, options in (("codec_only", "--headless"), ("scale1", ""), ("scale4", "--scale4")):
                start = time.monotonic()
                output = guest.command(f"/data/mediaprobe /data/{clip}.mpg --profile {options}", timeout=90)
                elapsed = time.monotonic() - start
                (root / f"{clip}-{mode}.log").write_text(output)
                assert "media: ended" in output and "media: profile Profile" in output, output
                assert "user fault" not in output and "media decode:" not in output, output
                timing = re.search(r"calibration ticks=(\d+) ms=(\d+)", output)
                assert timing and int(timing[2]) >= 200
                ticks_per_ms = int(timing[1]) / int(timing[2])
                profile = re.search(r"profile Profile \{([^}]+)\}", output)[1]
                counts = {name: int(value) for name, value in re.findall(r"(\w+): (\d+)", profile)}
                display = re.search(r"display ticks=(\d+) calls=(\d+) max_ms=(\d+) tick_max_ms=(\d+)", output)
                rows = re.search(r"rows packing_ticks=(\d+) span_ticks=(\d+) spans=(\d+)", output)
                assert rows
                memory = {phase: int(value) for phase, value in
                          re.findall(r"memory phase=(\w+) free=(\d+)", output)}
                owned = [int(value) for value in re.findall(r"owned_pages=(\d+)", output)]
                assert len(owned) == 5 and len(memory) == 4, (owned, memory)
                assert memory["paused_loaded"] >= memory["played_end"]
                assert memory["closed"] >= memory["paused_loaded"]
                after = free_pages(guest.command("mem"))
                assert after == before, (before, after)
                stats = re.search(r"stats=Stats \{([^}]+)\}", output)[1]
                stats = {name: int(value) for name, value in re.findall(r"(\w+): (\d+)", stats)}
                results.append({
                    "clip": clip, "mode": mode, "cpus": args.cpus,
                    "host_elapsed_seconds": elapsed, "guest_ticks_per_ms": ticks_per_ms,
                    "guest_tsc_intervals_include_preemption": True,
                    "profile": counts, "stats": stats,
                    "estimated_decode_ms": counts["decode_ticks"] / ticks_per_ms,
                    "estimated_rgb_ms": counts["rgb_ticks"] / ticks_per_ms,
                    "estimated_copy_ms": counts["copy_ticks"] / ticks_per_ms,
                    "estimated_display_ms": int(display[1]) / ticks_per_ms,
                    "display_calls": int(display[2]), "max_display_ms": int(display[3]),
                    "max_tick_ms": int(display[4]), "free_pages": memory,
                    "estimated_row_packing_ms": int(rows[1]) / ticks_per_ms,
                    "estimated_span_ms": int(rows[2]) / ticks_per_ms,
                    "span_calls": int(rows[3]),
                    "owned_pages": dict(zip(("before_load", "paused_loaded", "ready", "played_end", "closed"), owned)),
                    "free_before_and_after_process": before, "audio": "unsupported",
                })
                print(f"{clip} {mode}: {results[-1]}", flush=True)
        (root / "proof.json").write_text(json.dumps(results, indent=2))
        guest.halt()
    finally:
        (root / "guest.log").write_bytes(guest.transcript)
        guest.close()


if __name__ == "__main__":
    main()
