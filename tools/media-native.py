#!/usr/bin/env python3
"""Private genuine guest decode/presentation/PS2/lifecycle proof, no host rendering."""
import argparse
import json
import shutil
import subprocess
import time
from pathlib import Path
from smoke import Minik, ROOT, free_pages
from minikwm import Monitor, provision, upgrade, screenshot, send, key

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", type=Path, required=True)
    parser.add_argument("--cpus", type=int, choices=(2,4), default=2)
    parser.add_argument("--evidence", type=Path)
    args = parser.parse_args()
    root = args.evidence or ROOT / f"build/media-native-{args.cpus}"
    root.mkdir(parents=True, exist_ok=True)
    iso, blank, disk = root/"media.iso", root/"blank.img", root/"media.img"
    if disk.exists():
        raise RuntimeError("private proof disk already exists; choose a clean explicit evidence path")
    shutil.copyfile(args.iso, iso)
    binary = root/"mediaprobe"
    subprocess.run(["x86_64-linux-gnu-objcopy", "--strip-all",
                    ROOT/"target/x86_64-unknown-none/release/mediaprobe", binary], check=True)
    assert binary.stat().st_size < 1024*1024
    provision(blank)
    guest = Minik(iso=iso, disk=blank, network=False, cpus=args.cpus)
    try:
        guest.until("minik> ", timeout=90)
        guest.halt()
    finally:
        (root/"format.log").write_bytes(guest.transcript)
        guest.close()
    upgrade(blank, disk, additions=[f"/data/mediaprobe={binary}",
                                   f"/data/clip.mpg={ROOT/'build/media-fixtures/clip.mpg'}"])
    guest = Minik(iso=iso, disk=disk, network=False, cpus=args.cpus, qmp=root/"qmp.sock")
    monitor = None
    try:
        guest.until("minik> ",timeout=90)
        before = free_pages(guest.command("mem"))
        monitor = Monitor(root/"qmp.sock")
        send(guest, "/data/mediaprobe /data/clip.mpg")
        guest.until("media: ready",timeout=90)
        time.sleep(0.15)
        first = screenshot(monitor, root/"first.ppm")
        key(monitor,"spc")
        guest.until("media: paused=true",timeout=20)
        paused = screenshot(monitor,root/"paused.ppm")
        time.sleep(0.2)
        still = screenshot(monitor,root/"still.ppm")
        assert paused == still, "paused native framebuffer changed"
        key(monitor,"spc")
        guest.until("media: paused=false",timeout=20)
        time.sleep(0.4)
        second = screenshot(monitor,root/"second.ppm")
        def video(image):
            width,_,rgb = image
            return b"".join(rgb[((32+y)*width+32)*3:((32+y)*width+192)*3] for y in range(120))
        assert video(first) != video(second), "native decoded frames did not change"
        key(monitor,"r")
        guest.until("media: seek=0",timeout=20)
        guest.until("media: ended",timeout=30)
        guest.until("minik> ",timeout=20)
        after = free_pages(guest.command("mem"))
        assert after == before, (before,after)
        # Kill a looping process and verify lease/mappings are also reclaimed.
        output = guest.command("/data/mediaprobe /data/clip.mpg --loop &")
        import re
        pid = re.search(r"pid=(\d+)",output)
        if pid is None:
            pid = re.search(r"\[\d+\]\s+(\d+)",output)
        assert pid, output
        guest.until("media: ready",timeout=30)
        guest.command(f"kill {pid.group(1)}")
        time.sleep(0.1)
        assert free_pages(guest.command("mem")) == before
        (root/"proof.json").write_text(json.dumps({"cpus":args.cpus,"frames_changed":True,
            "pause_stable":True,"seek":True,"normal_and_kill_cleanup":True,
            "free_before":before,"free_after":after,"audio":"unsupported"},indent=2))
        guest.halt()
    finally:
        if monitor:
            monitor.socket.close()
        (root/"guest.log").write_bytes(guest.transcript)
        guest.close()
    print(f"Stopped private demo: {iso} {disk}; guest: /data/mediaprobe /data/clip.mpg --loop")
if __name__ == "__main__":
    main()
