#!/usr/bin/env python3
"""Generate original test patterns/tones, never a converted online video."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    output = args.out / "modern.webm"
    command = [
        "ffmpeg", "-v", "error", "-f", "lavfi", "-i",
        "testsrc2=size=160x90:rate=15:duration=4", "-f", "lavfi", "-i",
        "aevalsrc=0.18*sin(2*PI*440*t)|0.15*sin(2*PI*660*t):s=48000:d=4",
        "-c:v", "libvpx-vp9", "-profile:v", "0", "-pix_fmt", "yuv420p",
        "-b:v", "100k", "-g", "15", "-lag-in-frames", "0",
        "-auto-alt-ref", "0", "-threads", "1",
        "-c:a", "libopus", "-b:a", "48k", "-frame_duration", "20",
        "-map_metadata", "-1", "-f", "webm", "-y", str(output),
    ]
    subprocess.run(command, check=True)
    variants = []
    variant_commands = []
    for name, audio, extra in [
        ("video-tail.webm",
         "aevalsrc=0.18*sin(2*PI*440*t)|0.15*sin(2*PI*660*t):s=48000:d=2", []),
        ("speech-mode.webm",
         "aevalsrc=0.18*sin(2*PI*440*t)|0.15*sin(2*PI*660*t):s=48000:d=4",
         ["-application", "voip", "-b:a", "16k", "-cutoff", "8000"]),
    ]:
        variant = list(command)
        index = variant.index("aevalsrc=0.18*sin(2*PI*440*t)|0.15*sin(2*PI*660*t):s=48000:d=4")
        variant[index] = audio
        variant[-1] = str(args.out / name)
        variant[-2:-2] = extra
        subprocess.run(variant, check=True)
        variants.append(args.out / name)
        variant_commands.append(variant)
    for name, options in [
        ("unsupported-color.webm", ["-colorspace", "bt2020nc", "-color_trc", "smpte2084"]),
        ("unsupported-gap.webm", ["-output_ts_offset", "1"]),
    ]:
        variant = ["ffmpeg", "-v", "error", "-i", str(output), "-map", "0", "-c", "copy"]
        variant += options + ["-y", str(args.out / name)]
        subprocess.run(variant, check=True)
        variants.append(args.out / name)
        variant_commands.append(variant)
    for decoder, option, codec, form, name in [
        ("vp9", "-an", "rawvideo", "rawvideo", "reference.rgb"),
        ("opus", "-vn", "pcm_s16le", "s16le", "reference.pcm"),
    ]:
        cmd = ["ffmpeg", "-v", "error"]
        cmd += ["-c:v" if decoder == "vp9" else "-c:a", decoder]
        cmd += ["-i", str(output), option]
        cmd += ["-pix_fmt", "rgb24"] if decoder == "vp9" else ["-ar", "48000", "-ac", "2"]
        cmd += ["-c:v" if decoder == "vp9" else "-c:a", codec, "-f", form,
                "-y", str(args.out / name)]
        subprocess.run(cmd, check=True)
    files = [output, args.out / "reference.rgb", args.out / "reference.pcm"] + variants
    (args.out / "manifest.json").write_text(json.dumps({
        "origin": "Original generated FFmpeg testsrc2 and stereo mathematical tones",
        "license": "CC0-1.0; generated fixture contributed by this project",
        "playback_conversion": False,
        "encoder_command": command,
        "variant_encoder_commands": variant_commands,
        "ffmpeg_version": subprocess.check_output(["ffmpeg", "-version"], text=True).splitlines()[0],
        "files": [{"path": p.name, "bytes": p.stat().st_size,
                   "sha256": hashlib.sha256(p.read_bytes()).hexdigest()} for p in files],
    }, indent=2) + "\n")
    print(output)


if __name__ == "__main__":
    main()
