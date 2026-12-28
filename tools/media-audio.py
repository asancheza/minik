#!/usr/bin/env python3
"""Actual guest MP2/AC97 PCM, audio-clock video and lifecycle proof; private WAV device."""
import argparse
import array
import json
import math
from pathlib import Path
import re
import runpy
import shutil
import struct
import subprocess
import time
import wave

from smoke import Minik, ROOT, free_pages
from minikwm import Monitor, provision, upgrade, screenshot, send


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", type=Path, required=True)
    parser.add_argument("--cpus", type=int, choices=(2,4), required=True)
    parser.add_argument("--evidence", type=Path, required=True)
    args = parser.parse_args()
    root = args.evidence
    root.mkdir(parents=True, exist_ok=True)
    iso, blank, disk = root/"audio.iso", root/"blank.img", root/"audio.img"
    if disk.exists():
        raise RuntimeError("Choose a fresh private evidence path")
    shutil.copyfile(args.iso, iso)
    additions = []
    for name in ("audioprobe", "mediaprobe"):
        binary = root/name
        subprocess.run(["x86_64-linux-gnu-objcopy","--strip-all",
                        ROOT/"target/x86_64-unknown-none/release"/name,binary],check=True)
        assert binary.stat().st_size < 1024*1024
        additions.append(f"/data/{name}={binary}")
    additions += [f"/data/tone.mp2={ROOT/'build/audio-fixtures/tone.mp2'}",
                  f"/data/av.mpg={ROOT/'build/audio-fixtures/av.mpg'}",
                  f"/data/av-short.mpg={ROOT/'build/audio-fixtures/av-short.mpg'}",
                  f"/data/PL-MPEG-NOTICE={ROOT/'apps/media/NOTICE'}"]
    provision(blank)
    guest = Minik(iso=iso,disk=blank,network=False,cpus=args.cpus)
    try:
        guest.until("minik> ",timeout=90)
        guest.halt()
    finally:
        (root/"format.log").write_bytes(guest.transcript)
        guest.close()
    upgrade(blank,disk,additions=additions)
    capture = root/"capture.wav"
    guest = Minik(iso=iso,disk=disk,network=False,cpus=args.cpus,qmp=root/"qmp.sock",audio=capture)
    monitor = None
    try:
        boot = guest.until("minik> ",timeout=90)
        assert "audio: ICH AC97 48000Hz stereo S16" in boot,boot
        before = free_pages(guest.command("mem"))
        output = guest.command("/data/audioprobe /data/tone.mp2",timeout=30)
        (root/"audio-controls.log").write_text(output)
        assert all(text in output for text in ("native PCM frames=","playing AC97","pause stable",
                                               "mute/unmute","seek=1000","drained status=","audio: closed")),output
        assert "audioprobe:" not in output and "user fault" not in output,output
        assert free_pages(guest.command("mem")) == before
        for option,marker in (("--denied","unprivileged permission checks passed"),
                              ("--underrun","hardware underrun/recovery")):
            output = guest.command(f"/data/audioprobe {option}",timeout=20)
            assert marker in output,output
            assert free_pages(guest.command("mem")) == before
        for clip in ("av.mpg","av-short.mpg"):
            output = guest.command(f"/data/audioprobe /data/{clip} --av-actions",timeout=20)
            assert "AV pause/seek/end/restart passed" in output,output
            assert free_pages(guest.command("mem")) == before
        monitor = Monitor(root/"qmp.sock")
        send(guest,"/data/mediaprobe /data/av.mpg")
        ready = guest.until("media: ready",timeout=30)+guest.until("audio=AC97",timeout=30)
        time.sleep(0.35)
        first = screenshot(monitor,root/"video-first.ppm")
        time.sleep(0.35)
        second = screenshot(monitor,root/"video-second.ppm")
        def video(image):
            w,h,rgb=image
            return b"".join(rgb[((32+y)*w+32)*3:((32+y)*w+192)*3] for y in range(120))
        assert video(first) != video(second),"actual audio-clock video frames did not change"
        ended = guest.until("minik> ",timeout=30)
        (root/"video-audio.log").write_text(ready+ended)
        assert "media: ended duration=2000 position=2000" in ended,ended
        status = re.search(r"audio status=Ok\(AudioStatus \{([^}]+)",ended)
        # Depending on formatting, Result is unwrapped by the probe.
        if status is None: status = re.search(r"audio status=AudioStatus \{([^}]+)",ended)
        assert status,ended
        played = int(re.search(r"played_frames: (\d+)",status[1])[1])
        assert 95000 <= played <= 98000,played
        assert free_pages(guest.command("mem")) == before
        background = guest.command("/data/audioprobe --lease &")
        pid = re.search(r"\[\d+\]\s+(\d+)",background)
        assert pid,background
        if "audio: lease ready" not in background:
            guest.until("audio: lease ready",timeout=20)
        foreign = guest.command("/data/audioprobe --foreign")
        assert "foreign ownership checks passed" in foreign,foreign
        guest.command(f"kill {pid[1]}")
        assert free_pages(guest.command("mem")) == before
        for flag,marker in (("--fault","fault 6"),("--uid-drop","capability retired"),("--jail","capability retired")):
            output = guest.command(f"/data/audioprobe /data/tone.mp2 {flag}",timeout=30)
            assert marker in output,output
            assert free_pages(guest.command("mem")) == before
        guest.halt()
    finally:
        if monitor: monitor.socket.close()
        (root/"guest.log").write_bytes(guest.transcript)
        guest.close()
    guest = Minik(iso=iso,disk=disk,network=False,cpus=args.cpus,qmp=root/"absent.sock")
    monitor = None
    try:
        guest.until("minik> ",timeout=90)
        before_absent = free_pages(guest.command("mem"))
        output = guest.command("/data/audioprobe --absent")
        assert "missing device explicitly unavailable" in output,output
        monitor = Monitor(root/"absent.sock")
        send(guest,"/data/mediaprobe /data/av.mpg")
        output = guest.until("media: ready",timeout=30)+guest.until("audio=unsupported",timeout=30)
        assert "media audio unavailable:" in output,output
        output += guest.until("minik> ",timeout=30)
        assert "ended duration=2000 position=2000" in output,output
        assert free_pages(guest.command("mem")) == before_absent
        guest.halt()
    finally:
        if monitor: monitor.socket.close()
        (root/"absent.log").write_bytes(guest.transcript)
        guest.close()
    metadata = runpy.run_path(str(ROOT/"tools/upgrade-image.py"))
    image = disk.read_bytes()
    nodes = metadata["validate_image"](image)
    decoded = None
    for index,node in enumerate(nodes):
        if node and node[3] == b"/data/decoded.pcm":
            size = struct.unpack_from("<I",image,512+index*64+4)[0]
            start = metadata["METADATA"]+index*metadata["LARGE_CAPACITY"]
            decoded = image[start:start+size]
    expected = (ROOT/"build/audio-fixtures/reference.pcm").read_bytes()
    assert decoded and len(decoded) == len(expected)
    actual,reference = array.array("h"),array.array("h")
    actual.frombytes(decoded);reference.frombytes(expected)
    energy = sum(x*x for x in reference)
    relative_error = (sum((a-b)**2 for a,b in zip(actual,reference))/energy)**0.5
    correlation = sum(a*b for a,b in zip(actual,reference))/(sum(a*a for a in actual)*energy)**0.5
    assert relative_error < .1 and correlation > .995,(relative_error,correlation)
    with wave.open(str(capture),"rb") as stream:
        assert (stream.getframerate(),stream.getnchannels(),stream.getsampwidth()) == (48000,2,2)
        samples = array.array("h");samples.frombytes(stream.readframes(stream.getnframes()))
    nonzero = sum(abs(x)>100 for x in samples)
    assert nonzero > 48000,"no actual decoded PCM from guest DMA in QEMU WAV output"
    first_tone = next(i for i in range(len(samples)//2)
                      if max(abs(samples[i*2]),abs(samples[i*2+1])) > 100)
    tone_energy = []
    for channel,frequency in ((0,440),(1,660)):
        values = samples[(first_tone+512)*2+channel:(first_tone+4608)*2+channel:2]
        assert len(values) == 4096
        sine = sum(value*math.sin(2*math.pi*frequency*i/48000) for i,value in enumerate(values))
        cosine = sum(value*math.cos(2*math.pi*frequency*i/48000) for i,value in enumerate(values))
        fraction = 2*(sine*sine+cosine*cosine)/(len(values)*sum(value*value for value in values))
        assert fraction > .8,(channel,frequency,fraction)
        tone_energy.append(fraction)
    longest_silence = silence = 0
    for i in range(0,len(samples),2):
        silence = silence + 1 if samples[i] == 0 and samples[i+1] == 0 else 0
        longest_silence = max(longest_silence,silence)
    assert longest_silence >= 4000,"no actual muted PCM interval in private WAV output"
    (root/"proof.json").write_text(json.dumps({
        "cpus":args.cpus,"decoder_reference_relative_rms":relative_error,
        "decoder_reference_correlation":correlation,"wav_nonzero_samples":nonzero,
        "wav_longest_zero_stereo_frames":longest_silence,
        "wav_correct_440_660Hz_channel_energy_fraction":tone_energy,
        "actual_video_frames_changed":True,"video_consumed_pcm_frames":played,
        "pcm_pause_mute_seek_drain":True,"av_pause_seek_end_restart_and_short_audio":True,
        "owner_bad_pointer_kill_fault_uid_jail_cleanup":True,"hardware_underrun_recovery":True,
        "missing_device_explicit_and_video_fallback":True,
        "free_before_and_after":before,"device":"guest ICH AC97 -> private QEMU WAV",
        "physical_mac_speakers":"not verified","fixture":"original generated tone, not NASA audio",
    },indent=2))
    print(root/"proof.json")


if __name__=="__main__":
    main()
