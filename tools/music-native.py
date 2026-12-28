#!/usr/bin/env python3
"""Private native CC0 music/playlist/PCM proof; never modify a user's VM."""
import argparse
import array
import json
from pathlib import Path
import re
import shutil
import subprocess
import time
import wave
from smoke import Minik, ROOT, free_pages
from minikwm import provision, upgrade, send

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso",type=Path,required=True)
    parser.add_argument("--cpus",type=int,choices=(2,4),required=True)
    parser.add_argument("--evidence",type=Path,required=True)
    parser.add_argument("--full-playlist",action="store_true",help="Also play all full songs in real time")
    args = parser.parse_args()
    root = args.evidence
    root.mkdir(parents=True,exist_ok=True)
    disk,blank,iso = root/"music.img",root/"blank.img",root/"music.iso"
    if disk.exists(): raise RuntimeError("Choose a fresh private evidence path")
    shutil.copyfile(args.iso,iso)
    binary = root/"music"
    subprocess.run(["x86_64-linux-gnu-objcopy","--strip-all",
                    ROOT/"target/x86_64-unknown-none/release/music",binary],check=True)
    assert binary.stat().st_size < 1024*1024
    provision(blank)
    guest = Minik(iso=iso,disk=blank,network=False,cpus=args.cpus)
    try:
        guest.until("minik> ",timeout=90);guest.halt()
    finally: guest.close()
    assets = ROOT/"apps/music"
    catalog = json.loads((assets/"catalog.json").read_text())
    additions = [f"/data/music-player={binary}",f"/data/music-CREDITS={assets/'NOTICE'}",
                 f"/data/PL-MPEG-NOTICE={ROOT/'apps/media/NOTICE'}"]
    additions += [f"/data/music/{name}={assets/name}" for name in
                  [track["file"] for track in catalog] + ["catalog.json"]]
    upgrade(blank,disk,additions=additions)
    capture = root/"music.wav"
    guest = Minik(iso=iso,disk=disk,network=False,cpus=args.cpus,audio=capture)
    def press(keys):
        guest.process.stdin.write(keys.encode());guest.process.stdin.flush()
    def progress():
        text = guest.until("underruns=",timeout=10)+guest.until("\n",timeout=10)
        match = re.search(r"position_ms=(\d+) duration_ms=(\d+) played=(\d+) underruns=(\d+)",text)
        assert match,text
        return tuple(int(x) for x in match.groups())
    try:
        guest.until("minik> ",timeout=90)
        before = free_pages(guest.command("mem"))
        listing = guest.command("/data/music-player --list")
        assert all(track["title"] in listing for track in catalog)
        assert "CC0-1.0" in listing
        send(guest,"/data/music-player")
        guest.until("duration_ms=54168",timeout=30)
        guest.until("q quit",timeout=10)
        moving = progress()
        assert moving[2] > 0,moving
        press(" ")
        guest.until("music: state=Paused",timeout=10)
        paused = progress();still = progress()
        assert paused[2] == still[2],(paused,still)
        press("s")
        guest.until("music: stopped",timeout=10)
        stopped = progress()
        assert stopped[0] == 0 and stopped[2] == 0,stopped
        press(" ");guest.until("music: state=Playing",timeout=10)
        press("m-+m")
        guest.until("music: muted=true",timeout=10)
        guest.until("music: volume=900",timeout=10)
        guest.until("music: volume=1000",timeout=10)
        guest.until("music: muted=false",timeout=10)
        press("ddddd")
        for _ in range(5): guest.until("music: seek_ms=",timeout=15)
        guest.until("music: track=2 Night",timeout=20) # Actual drained PCM -> next track.
        guest.until("duration_ms=43512",timeout=10)
        assert progress()[2] > 0
        press("n")
        guest.until("music: track=3 Inspiration",timeout=15)
        guest.until("duration_ms=128136",timeout=10)
        assert progress()[2] > 0
        press("p")
        guest.until("music: track=2 Night",timeout=15)
        press("1r")
        guest.until("music: track=1 Final Bell",timeout=15)
        guest.until("music: repeat=true",timeout=10)
        press("ddddd")
        for _ in range(5): guest.until("music: seek_ms=",timeout=15)
        guest.until("music: track=1 Final Bell",timeout=20) # Actual repeat on drain.
        press("rq")
        guest.until("music: repeat=false",timeout=10)
        guest.until("minik> ",timeout=10)
        assert free_pages(guest.command("mem")) == before
        for index, track in enumerate(catalog[3:], start=3):
            send(guest, f"/data/music-player {index+1}")
            guest.until(f"duration_ms={track['duration_ms']}", timeout=30)
            guest.until("q quit", timeout=10)
            assert progress()[2] > 0, track
            press(" ")
            guest.until("music: state=Paused", timeout=10)
            paused = progress()
            assert progress()[2] == paused[2], track
            press("q")
            guest.until("minik> ", timeout=10)
            assert free_pages(guest.command("mem")) == before
        if args.full_playlist:
            send(guest,"/data/music-player --background")
            full = guest.until("music: track=1",timeout=30)
            for index in range(1, len(catalog)):
                full += guest.until(f"music: track={index+1} ",timeout=catalog[index-1]["duration_ms"]/1000+25)
            full += guest.until("music: playlist ended",timeout=catalog[-1]["duration_ms"]/1000+25)
            full += guest.until("minik> ",timeout=10)
            assert all(int(value) == 0 for value in re.findall(r"underruns=(\d+)",full)),full
            assert free_pages(guest.command("mem")) == before
            (root/"full-playlist.log").write_text(full)
        # Kernel kill retirement and fresh lease after user cleanup.
        output = guest.command("/data/music-player --background &",timeout=15)
        pid = re.search(r"\[\d+\]\s+(\d+)",output)
        assert pid,output
        guest.until("music: track=1",timeout=20)
        killed = guest.command(f"kill {pid[1]}")
        if "done 137" not in killed:
            guest.until("done 137",timeout=10)
            guest.until("minik> ",timeout=10)
        assert free_pages(guest.command("mem")) == before
        guest.halt()
    finally:
        (root/"guest.log").write_bytes(guest.transcript)
        guest.close()
    guest = Minik(iso=iso,disk=disk,network=False,cpus=args.cpus)
    try:
        guest.until("minik> ",timeout=90)
        before_absent = free_pages(guest.command("mem"))
        output = guest.command("/data/music-player",timeout=20)
        assert "music playback: System(-23)" in output,output
        assert free_pages(guest.command("mem")) == before_absent
        guest.halt()
    finally:
        (root/"absent.log").write_bytes(guest.transcript);guest.close()
    with wave.open(str(capture),"rb") as stream:
        assert (stream.getframerate(),stream.getnchannels(),stream.getsampwidth()) == (48000,2,2)
        pcm = array.array("h");pcm.frombytes(stream.readframes(stream.getnframes()))
    nonzero = sum(abs(value)>100 for value in pcm)
    assert nonzero > 48000 and len(set(pcm)) > 2000,"no real musical PCM in guest AC97 output"
    (root/"proof.json").write_text(json.dumps({
        "cpus":args.cpus,"tracks":[track["title"] for track in catalog],"license":"CC0-1.0",
        "pause_pcm_clock_stable":True,"next_previous_select":True,"natural_drain_advance_repeat":True,
        "seek_mute_volume":True,"stop_resets_position_and_pcm_clock":True,
        "normal_kill_absent_device_cleanup":True,
        "all_catalog_tracks_played_and_pause_clock_verified":True,
        "wav_audible_samples":nonzero,"wav_unique_s16_values":len(set(pcm)),
        "full_assets_not_excerpts":True,"physical_mac_speakers":"not verified",
        "all_full_songs_played_in_real_time":args.full_playlist,
    },indent=2))
    print(root/"proof.json")

if __name__=="__main__": main()
