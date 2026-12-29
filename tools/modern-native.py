#!/usr/bin/env python3
"""Private real VP9/Opus guest display, AC97 PCM, controls and reclamation proof."""
import argparse
import array
import hashlib
import json
from pathlib import Path
import re
import runpy
import struct
import subprocess
import time
import wave

from smoke import Minik, ROOT, free_pages
from minikwm import Monitor, provision, upgrade, screenshot, send

keys = runpy.run_path(str(ROOT / "tools/graphical-terminal.py"))["keys"]


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--iso", type=Path, required=True)
    parser.add_argument("--cpus", type=int, choices=(2, 4), required=True)
    parser.add_argument("--evidence", type=Path, required=True)
    args = parser.parse_args()
    root = args.evidence.resolve()
    root.mkdir(parents=True, exist_ok=True)
    blank, disk = root / "blank.img", root / "modern.img"
    if disk.exists():
        raise RuntimeError("Use a fresh private evidence directory")
    binary = root / "modernprobe"
    subprocess.run(["x86_64-linux-gnu-objcopy", "--strip-all",
                    ROOT / "target/x86_64-unknown-none/release/modernprobe", binary], check=True)
    assert binary.stat().st_size <= 1024 * 1024
    notices = root / "MODERN-NOTICES"
    notices.write_bytes(b"\n".join((ROOT / "apps/media-modern/vendor" / name).read_bytes()
                       for name in ("vpx/LICENSE", "vpx/PATENTS", "opus/COPYING", "nestegg/LICENSE")))
    provision(blank)
    guest = Minik(iso=args.iso, disk=blank, network=False, cpus=args.cpus)
    try:
        guest.until("minik> ", timeout=90)
        guest.halt()
    finally:
        guest.close()
    fixture = ROOT / "build/modern-fixture/modern.webm"
    bad = root / "invalid.webm"
    bad.write_bytes(b"not WebM")
    truncated = root / "truncated.webm"
    truncated.write_bytes(fixture.read_bytes()[:fixture.stat().st_size//2])
    unsupported = root / "unsupported.webm"
    unsupported.write_bytes(fixture.read_bytes().replace(b"V_VP9", b"V_VP8"))
    upgrade(blank, disk, additions=[
        f"/data/modernprobe={binary}", f"/data/modern.webm={fixture}",
        f"/data/invalid.webm={bad}", f"/data/MODERN-NOTICES={notices}",
        f"/data/truncated.webm={truncated}", f"/data/unsupported.webm={unsupported}",
        f"/data/video-tail.webm={ROOT / 'build/modern-fixture/video-tail.webm'}",
        f"/data/speech-mode.webm={ROOT / 'build/modern-fixture/speech-mode.webm'}",
        f"/data/unsupported-color.webm={ROOT / 'build/modern-fixture/unsupported-color.webm'}",
        f"/data/unsupported-gap.webm={ROOT / 'build/modern-fixture/unsupported-gap.webm'}",
    ])
    wav = root / "modern.wav"
    guest = Minik(iso=args.iso, disk=disk, network=False, cpus=args.cpus,
                  qmp=root / "qmp.sock", audio=wav)
    monitor = None
    runs = []
    try:
        boot = guest.until("minik> ", timeout=90)
        assert "audio: ICH AC97 48000Hz stereo S16" in boot
        before = free_pages(guest.command("mem"))
        decoded = guest.command("/data/modernprobe /data/modern.webm --decode", timeout=30)
        assert "native reference decoded" in decoded and "audio_frames: 192000" in decoded, decoded
        assert "modernprobe:" not in decoded and "user fault" not in decoded, decoded
        assert free_pages(guest.command("mem")) == before
        runs.append({"case": "complete native reference decode", "output": decoded})
        monitor = Monitor(root / "qmp.sock")
        send(guest, "/data/modernprobe /data/modern.webm")
        ready = guest.until("modern: ready", timeout=30)
        time.sleep(0.3)
        first = screenshot(monitor, root / "first.ppm")
        time.sleep(0.3)
        second = screenshot(monitor, root / "second.ppm")
        def pixels(image):
            w, h, rgb = image
            return b"".join(rgb[((32+y)*w+32)*3:((32+y)*w+352)*3] for y in range(180))
        assert pixels(first) != pixels(second), "No changing decoded VP9 display frames"
        keys(monitor, "spc")
        paused = guest.until("modern: keyboard pause stable frames=", timeout=10)
        paused += guest.until("modern: paused=true", timeout=10)
        time.sleep(0.15)
        keys(monitor, "spc")
        resumed = guest.until("modern: paused=false", timeout=10)
        ended = guest.until("minik> ", timeout=30)
        full = ready + paused + resumed + ended
        assert "modern: ended status=" in full and "modernprobe:" not in full, full
        assert "user fault" not in full, full
        assert "audio_frames: 192000" in full and "video_frames: 60" in full, full
        played = int(re.search(r"ended status=.*?played_frames: (\d+)", full)[1])
        assert played == 192000, full
        timing = re.search(
            r"ended status=.*?underruns: (\d+),.*?selected=(\d+) dropped=(\d+) decode_max_ms=(\d+) paint_max_ms=(\d+)",
            full,
        )
        assert timing and int(timing[2]) > 0 and int(timing[2]) + int(timing[3]) == 60, full
        performance = dict(zip(("underruns", "selected", "dropped", "maximum_decode_ms", "maximum_paint_ms"),
                               map(int, timing.groups())))
        assert "fresh lease after close" in full
        assert free_pages(guest.command("mem")) == before
        runs.append({"case": "real-display-PS2-pause-resume-EOF", "output": full})
        for options, marker in [
            ("--cancel", "modern: cancel status="),
            ("--selftest --headless", "modern: pause stable frames="),
        ]:
            output = guest.command(f"/data/modernprobe /data/modern.webm {options}", timeout=30)
            assert marker in output and "fresh lease after close" in output, output
            if options == "--cancel":
                assert "cancelled frame and controls retired" in output, output
            assert "modernprobe:" not in output and "user fault" not in output, output
            assert free_pages(guest.command("mem")) == before
            runs.append({"case": options, "output": output})
        output = guest.command("/data/modernprobe /data/modern.webm --default-profile --headless", timeout=30)
        assert "modernprobe: System(" in output and "modern: ready" not in output, output
        assert free_pages(guest.command("mem")) == before
        runs.append({"case": "512-page default rejects bounded reservation", "output": output})
        for name in ("invalid", "truncated", "unsupported", "unsupported-color", "unsupported-gap"):
            output = guest.command(f"/data/modernprobe /data/{name}.webm", timeout=20)
            assert "modernprobe: Decoder(" in output, output
            assert free_pages(guest.command("mem")) == before
            runs.append({"case": name, "output": output})
        for name, frames in [("video-tail", 96000), ("speech-mode", 192000)]:
            options = "--tail-selftest" if name == "video-tail" else ""
            output = guest.command(f"/data/modernprobe /data/{name}.webm --headless {options}", timeout=30)
            selection = re.search(r"selected=(\d+) dropped=(\d+)", output)
            assert f"played_frames: {frames}," in output and selection, output
            assert int(selection[1]) > 0 and int(selection[1]) + int(selection[2]) == 60, output
            assert "ended status=" in output and "fresh lease after close" in output, output
            assert "modernprobe:" not in output and "user fault" not in output, output
            if name == "video-tail":
                assert "pause stable frames=96000" in output and "modern: resumed" in output, output
            assert free_pages(guest.command("mem")) == before
            runs.append({"case": name, "output": output})
        background = guest.command("/data/modernprobe /data/modern.webm --headless &")
        pid = re.search(r"\[\d+\]\s+(\d+)", background)
        assert pid, background
        if "modern: ready" not in background:
            guest.until("modern: ready", timeout=30)
        output = guest.command(f"kill {pid[1]}")
        assert free_pages(guest.command("mem")) == before
        runs.append({"case": "kill active decoder/PCM owner", "output": background+output})
        output = guest.command("/data/modernprobe /data/modern.webm --headless", timeout=30)
        assert "ended status=" in output and "fresh lease after close" in output, output
        assert "modernprobe:" not in output and "user fault" not in output, output
        assert free_pages(guest.command("mem")) == before
        runs.append({"case": "fresh playback after killed owner", "output": output})
        guest.halt()
    finally:
        if monitor:
            monitor.socket.close()
        (root / "guest.log").write_bytes(guest.transcript)
        guest.close()
    absent = Minik(iso=args.iso, disk=disk, network=False, cpus=args.cpus)
    try:
        absent.until("minik> ", timeout=90)
        baseline_absent = free_pages(absent.command("mem"))
        output = absent.command("/data/modernprobe /data/modern.webm --headless", timeout=30)
        assert "modernprobe: System(" in output and "modern: ready" not in output, output
        assert free_pages(absent.command("mem")) == baseline_absent
        runs.append({"case": "real no-AC97 device error", "output": output})
        absent.halt()
    finally:
        (root / "absent.log").write_bytes(absent.transcript)
        absent.close()
    with wave.open(str(wav), "rb") as stream:
        assert (stream.getframerate(), stream.getnchannels(), stream.getsampwidth()) == (48000, 2, 2)
        pcm = array.array("h")
        pcm.frombytes(stream.readframes(stream.getnframes()))
    assert sum(abs(value) > 100 for value in pcm) > 100000
    assert len(set(pcm)) > 2000
    metadata = runpy.run_path(str(ROOT / "tools/upgrade-image.py"))
    image = disk.read_bytes()
    nodes = metadata["validate_image"](image)
    extracted = {}
    for index, node in enumerate(nodes):
        if node and node[3] in (b"/data/modern-decoded.pcm", b"/data/modern-decoded.rgb"):
            size = struct.unpack_from("<I", image, 512+index*64+4)[0]
            start = metadata["METADATA"]+index*metadata["LARGE_CAPACITY"]
            extracted[node[3]] = image[start:start+size]
    reference = array.array("h")
    reference.frombytes((ROOT / "build/modern-fixture/reference.pcm").read_bytes())
    actual = array.array("h")
    actual.frombytes(extracted[b"/data/modern-decoded.pcm"])
    assert len(actual) == len(reference) == 384000
    rms = (sum((a-b)**2 for a, b in zip(actual, reference))/sum(b*b for b in reference))**0.5
    assert rms < .03, rms
    reference_rgb = (ROOT / "build/modern-fixture/reference.rgb").read_bytes()
    size = 160*90*3
    chosen = b"".join(reference_rgb[n*size:(n+1)*size] for n in (0, 30, 59))
    actual_rgb = extracted[b"/data/modern-decoded.rgb"]
    assert len(actual_rgb) == len(chosen)
    mae = sum(abs(a-b) for a, b in zip(actual_rgb, chosen))/len(chosen)
    assert mae < 2, mae
    result = {
        "cpus": args.cpus, "iso_sha256": digest(args.iso),
        "binary": {"bytes": binary.stat().st_size, "sha256": digest(binary)},
        "fixture_sha256": digest(fixture), "actual_pcm_frames": len(pcm)//2,
        "pcm_peak": max(abs(value) for value in pcm), "baseline_free_pages": before,
        "native_complete_PCM_vs_FFmpeg_relative_RMS": rms,
        "native_frames_0_30_59_vs_FFmpeg_RGB_MAE": mae,
        "display_playback_measured_performance": performance,
        "exact_reclaim_after_every_run": True, "runs": runs,
        "changing_native_VP9_frames": True, "native_Opus_AC97_PCM": True,
        "stack": "Original 64KiB process stack; instrumented C call-chain usage in output",
        "youtube_playback": False, "network_streaming": False,
        "physical_speakers": "not verified",
    }
    (root / "proof.json").write_text(json.dumps(result, indent=2) + "\n")
    print(f"PASS modern native {args.cpus} CPUs: {root / 'proof.json'}")


if __name__ == "__main__":
    main()
