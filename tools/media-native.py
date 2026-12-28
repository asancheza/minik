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
    parser.add_argument("--scale4", action="store_true")
    parser.add_argument("--clip",type=Path,default=ROOT/"build/media-fixtures/clip.mpg")
    parser.add_argument("--reference",type=Path,default=ROOT/"build/media-fixtures/reference.rgb")
    parser.add_argument("--width",type=int,default=160)
    parser.add_argument("--height",type=int,default=120)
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
    corrupt = bytearray(args.clip.read_bytes())
    slice_at = corrupt.find(b"\x00\x00\x01\x01")
    assert slice_at >= 0
    corrupt[slice_at+3] = 0xaf
    (root/"bad.mpg").write_bytes(corrupt)
    upgrade(blank, disk, additions=[f"/data/mediaprobe={binary}",
                                   f"/data/clip.mpg={args.clip}",
                                   f"/data/PL-MPEG-NOTICE={ROOT/'apps/media/NOTICE'}",
                                   f"/data/bad.mpg={root/'bad.mpg'}"])
    guest = Minik(iso=iso, disk=disk, network=False, cpus=args.cpus, qmp=root/"qmp.sock")
    monitor = None
    try:
        guest.until("minik> ",timeout=90)
        before = free_pages(guest.command("mem"))
        monitor = Monitor(root/"qmp.sock")
        send(guest, "/data/mediaprobe /data/clip.mpg"+(" --scale4" if args.scale4 else ""))
        guest.until("media: ready",timeout=90)
        time.sleep(0.15)
        first = screenshot(monitor, root/"first.ppm")
        key(monitor,"spc")
        guest.until("media: paused=true",timeout=20)
        paused = screenshot(monitor,root/"paused.ppm")
        first = paused
        time.sleep(0.2)
        still = screenshot(monitor,root/"still.ppm")
        assert paused == still, "paused native framebuffer changed"
        key(monitor,"spc")
        guest.until("media: paused=false",timeout=20)
        time.sleep(0.4)
        key(monitor,"spc")
        guest.until("media: paused=true",timeout=20)
        second = screenshot(monitor,root/"second.ppm")
        key(monitor,"spc")
        guest.until("media: paused=false",timeout=20)
        def video(image):
            width,height,rgb = image
            scale = min(4,width//args.width,(height-20)//args.height) if args.scale4 else 1
            left,top = ((width-args.width*scale)//2,(height-args.height*scale)//2) if args.scale4 else (32,32)
            return b"".join(rgb[((top+y*scale)*width+left+x*scale)*3:((top+y*scale)*width+left+x*scale)*3+3]
                            for y in range(args.height) for x in range(args.width))
        assert video(first) != video(second), "native decoded frames did not change"
        reference = args.reference.read_bytes()
        frame_size = args.width*args.height*3
        def closest(image):
            actual = video(image)
            errors = [sum(abs(a-b) for a,b in zip(actual,reference[at:at+frame_size]))/frame_size
                      for at in range(0,len(reference),frame_size)]
            return min(errors),errors.index(min(errors))
        key(monitor,"r")
        guest.until("media: seek=0",timeout=20)
        ended = guest.until("media: ended",timeout=30)+guest.until("minik> ",timeout=20)
        import re
        times = re.search(r"ended duration=(\d+) position=(\d+)",ended)
        assert times and times[1] == times[2],ended
        after = free_pages(guest.command("mem"))
        assert after == before, (before,after)
        first_error,first_index = closest(first)
        second_error,second_index = closest(second)
        assert first_error < 3 and second_error < 3, (first_error,second_error)
        assert first_index != second_index
        rejected = guest.command("/data/mediaprobe /data/bad.mpg",timeout=30)
        assert "media decode: Decoder(-5)" in rejected,rejected
        assert free_pages(guest.command("mem")) == before
        # Kill a looping process and verify lease/mappings are also reclaimed.
        output = guest.command("/data/mediaprobe /data/clip.mpg --loop"+(" --scale4" if args.scale4 else "")+" &")
        pid = re.search(r"pid=(\d+)",output)
        if pid is None:
            pid = re.search(r"\[\d+\]\s+(\d+)",output)
        assert pid, output
        guest.until("media: ready",timeout=30)
        guest.command(f"kill {pid.group(1)}")
        time.sleep(0.1)
        assert free_pages(guest.command("mem")) == before
        (root/"proof.json").write_text(json.dumps({"cpus":args.cpus,"frames_changed":True,
            "scale_requested":4 if args.scale4 else 1,"dimensions":[args.width,args.height],
            "reference_first_error":first_error,
            "reference_second_error":second_error,
            "pause_stable":True,"seek":True,"normal_and_kill_cleanup":True,
            "corrupt_slice_rejected_and_reclaimed":True,
            "free_before":before,"free_after":after,"audio":"unsupported"},indent=2))
        guest.halt()
    finally:
        if monitor:
            monitor.socket.close()
        (root/"guest.log").write_bytes(guest.transcript)
        guest.close()
    print(f"Stopped private demo: {iso} {disk}; guest: /data/mediaprobe /data/clip.mpg --loop"+(" --scale4" if args.scale4 else ""))
if __name__ == "__main__":
    main()
