#!/usr/bin/env python3
"""HOST-only driver/controller/writer tests and real ffprobe/ffmpeg interoperability."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]


def run(*args, **kwargs):
    return subprocess.run(args, cwd=ROOT, check=True, **kwargs)


def main():
    with tempfile.TemporaryDirectory(prefix="minik-recorder-host-") as directory:
        out = Path(directory)
        abi = out / "libminik_abi.rlib"
        run("rustc", "--edition=2021", "--crate-name", "minik_abi", "--crate-type",
            "rlib", "abi/src/lib.rs", "-o", str(abi))
        for source in ("audio-capture-host", "recorder-client-host"):
            binary = out / source
            run("rustc", "--edition=2021", "--test", f"tools/{source}.rs",
                "--extern", f"minik_abi={abi}", "-o", str(binary))
            run(str(binary), env={**os.environ,
                "MINIK_RECORDER_HOST_CONTROLLER_OUTPUT": str(out / "controller.mkv")})
        fixture = out / "fixture.mkv"
        binary = out / "writer"
        run("rustc", "--edition=2021", "tools/recorder-client-host.rs",
            "--extern", f"minik_abi={abi}", "-o", str(binary))
        run(str(binary), str(fixture))
        if not (shutil.which("ffprobe") and shutil.which("ffmpeg")):
            print("SKIP ffprobe/ffmpeg interoperability: tools absent (HOST contracts passed)")
            return
        probe = json.loads(run("ffprobe", "-v", "error", "-show_streams", "-show_packets",
                               "-of", "json", str(fixture), capture_output=True).stdout)
        streams = probe["streams"]
        assert len(streams) == 3, streams
        assert [(s["codec_name"], s["codec_type"]) for s in streams] == [
            ("rawvideo", "video"), ("pcm_s16le", "audio"), ("pcm_s16le", "audio")]
        assert (streams[0]["width"], streams[0]["height"]) == (160, 100)
        assert all((s["sample_rate"], s["channels"]) == ("48000", 2) for s in streams[1:])
        times = [[float(p["pts_time"]) for p in probe["packets"] if p["stream_index"] == i]
                 for i in range(3)]
        assert times == [[0, 0.5, 1.3], [0, 1.3], [0, 1.3]], times
        video = run("ffmpeg", "-v", "error", "-i", str(fixture), "-map", "0:v:0",
                    "-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgb24", "-",
                    capture_output=True).stdout
        assert video == bytes([255, 0, 0]) * (160 * 50) + bytes([0, 0, 255]) * (160 * 50)
        for i, expected in [(0, bytes([1, 0, 2, 0, 3, 0, 4, 0]) * 2),
                            (1, bytes([10, 0, 20, 0, 30, 0, 40, 0]) * 2)]:
            pcm = run("ffmpeg", "-v", "error", "-i", str(fixture), "-map", f"0:a:{i}",
                      "-f", "s16le", "-", capture_output=True).stdout
            assert pcm == expected, (i, len(pcm))
        controller = out / "controller.mkv"
        actual = json.loads(run("ffprobe", "-v", "error", "-show_packets", "-of", "json",
                                str(controller), capture_output=True).stdout)
        assert [[float(p["pts_time"]) for p in actual["packets"] if p["stream_index"] == i]
                for i in range(2)] == [[0, 0.5], [0, 0.5]]
        pcm = run("ffmpeg", "-v", "error", "-i", str(controller), "-map", "0:a:0",
                  "-f", "s16le", "-", capture_output=True).stdout
        assert pcm == bytes([11, 0, 12, 0, 13, 0, 14, 0, 5, 0, 6, 0, 7, 0, 8, 0]), pcm
        video = run("ffmpeg", "-v", "error", "-i", str(controller), "-map", "0:v:0",
                    "-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgb24", "-",
                    capture_output=True).stdout
        assert video == bytes([0x12, 0x34, 0x56]) * 16000
        print("PASS HOST: real driver/controller + Matroska decode, orientation, PCM and timestamp gaps")
        print("Native capture, physical microphone routing, FPS and duration remain UNVERIFIED")


if __name__ == "__main__":
    main()
