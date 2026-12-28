#!/usr/bin/env python3
"""Verify minimal desktop runtime against its own kernel and captured AC97 PCM."""
import argparse
from pathlib import Path
import wave

from smoke import Minik, free_pages


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", type=Path, required=True)
    parser.add_argument("--evidence", type=Path, required=True)
    parser.add_argument("--cpus", type=int, choices=(2, 4), required=True)
    args = parser.parse_args()
    args.evidence.mkdir(parents=True, exist_ok=False)
    capture = args.evidence.resolve() / "capture.wav"
    guest = Minik(iso=args.iso.resolve(), network=False, cpus=args.cpus,
                  qemu_args=("-audiodev", f"wav,id=audio,path={capture},out.frequency=48000,out.channels=2,out.format=s16",
                             "-device", "AC97,audiodev=audio"))
    try:
        boot = guest.until("minik> ", timeout=90)
        assert "audio: ICH AC97" in boot, boot
        before = free_pages(guest.command("mem"))
        for mode, marker in (
            ("app-runtime", "100 detached tasks OK"),
            ("app-runtime-audio", "exact frames/reopen OK"),
        ):
            output = guest.command(f"probe {mode}", timeout=40)
            assert marker in output, output
            assert "user fault" not in output and "stack guard" not in output, output
            assert free_pages(guest.command("mem")) == before
        guest.halt()
    finally:
        (args.evidence / "guest.log").write_bytes(guest.transcript)
        guest.close()
    with wave.open(str(capture), "rb") as stream:
        assert (stream.getframerate(), stream.getnchannels(), stream.getsampwidth()) == (48000, 2, 2)
        pcm = stream.readframes(stream.getnframes())
        assert any(pcm), "AC97 capture is silent"
    print(f"app runtime: {args.cpus} CPU native API, reclamation and nonzero PCM passed")


if __name__ == "__main__":
    main()
