#!/usr/bin/env python3
"""Generate original small MPEG fixtures; never download proprietary media."""
from pathlib import Path
import subprocess
import argparse
ROOT = Path(__file__).resolve().parent.parent
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--out",type=Path,default=ROOT/"build/media-fixtures")
parser.add_argument("--reference-frames",type=int,default=0)
parser.add_argument("--audio",action="store_true",help="Generate original MP2/AV fixtures instead")
args = parser.parse_args()
OUT = args.out.resolve()
OUT.mkdir(parents=True, exist_ok=True)
if args.audio:
    source = "aevalsrc=0.2*sin(2*PI*440*t)|0.2*sin(2*PI*660*t):s=48000:d=2"
    subprocess.run(["ffmpeg","-v","error","-f","lavfi","-i",source,
                    "-c:a","mp2","-b:a","128k","-f","mp2","-y",str(OUT/"tone.mp2")],check=True)
    subprocess.run(["ffmpeg","-v","error","-i",str(OUT/"tone.mp2"),
                    "-f","s16le","-y",str(OUT/"reference.pcm")],check=True)
    for name,seconds in (("av.mpg",2),("av-short.mpg",0.5)):
        subprocess.run(["ffmpeg","-v","error","-f","lavfi","-i",
                        "testsrc2=size=160x120:rate=25:duration=2",
                        "-f","lavfi","-i",source.replace(":d=2",f":d={seconds}"),
                        "-c:v","mpeg1video","-g","12","-bf","0","-b:v","200k",
                        "-c:a","mp2","-b:a","128k","-f","mpeg","-y",str(OUT/name)],check=True)
    raise SystemExit(0)
def encode(name, size, seconds, rate, container, gop):
    subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i",
                    f"testsrc2=size={size}:rate=25:duration={seconds}", "-an",
                    "-c:v", "mpeg1video", "-g", str(gop), "-bf", "0", "-b:v",
                    rate, "-f", container, "-y", str(OUT/name)], check=True)
encode("clip.mpg", "160x120", 2, "200k", "mpeg", 12)
encode("low.ts", "160x120", 1, "160k", "mpegts", 25)
encode("high.ts", "320x240", 1, "600k", "mpegts", 25)
# FFmpeg's TS muxer declares MPEG-1 as stream_type 0x02. Correct its PMT to
# ISO/IEC 13818-1 stream_type 0x01; elementary video bytes remain unmodified.
def crc(data):
    value = 0xffffffff
    for byte in data:
        value ^= byte << 24
        for _ in range(8):
            value = ((value << 1) ^ (0x04c11db7 if value & 0x80000000 else 0)) & 0xffffffff
    return value
for name in ("low.ts", "high.ts"):
    data = bytearray((OUT/name).read_bytes())
    for base in range(0, len(data), 188):
        packet = data[base:base+188]
        pid = ((packet[1]&31)<<8)|packet[2]
        if pid != 4096:
            continue
        offset = 4 + (1+packet[4] if packet[3]&32 else 0)
        at = base+offset+1+packet[offset]
        end = at+3+((data[at+1]&15)<<8)+data[at+2]
        assert data[at] == 2 and data[at+12] == 2
        data[at+12] = 1
        data[end-4:end] = crc(data[at:end-4]).to_bytes(4,"big")
    (OUT/name).write_bytes(data)
subprocess.run(["ffmpeg", "-v", "error", "-i", str(OUT/"clip.mpg"),
                *(["-frames:v",str(args.reference_frames)] if args.reference_frames else []),
                "-f", "rawvideo", "-pix_fmt", "rgb24", "-y",
                str(OUT/"reference.rgb")], check=True)
