#!/usr/bin/env python3
"""Real authorized video inside production native WM; private disks and actual QEMU pixels."""
import argparse
import json
from pathlib import Path
import re
import runpy
import subprocess
import tempfile

from smoke import Minik,ROOT,contains,free_pages
from minikwm import Monitor,key,mouse,move,screenshot,pixel,send

provision=runpy.run_path(str(ROOT/"tools/disk-image.py"))["provision"]
upgrade=runpy.run_path(str(ROOT/"tools/upgrade-image.py"))["upgrade"]


def frame(guest):
    output=guest.until("minikwm: repaint complete",timeout=180)
    matches=re.findall(r"video: sample time=(\d+) at=(\d+),(\d+) rgb=(\d+),(\d+),(\d+)",output)
    return [tuple(map(int,sample)) for sample in matches[-3:]]


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--iso",type=Path,required=True)
    p.add_argument("--binary",type=Path,required=True)
    p.add_argument("--clip",type=Path,required=True)
    p.add_argument("--fast-clip",type=Path)
    p.add_argument("--evidence",type=Path,required=True)
    p.add_argument("--cpus",type=int,choices=(2,4),default=2)
    args=p.parse_args()
    args.evidence.mkdir(parents=True,exist_ok=True)
    root=Path(tempfile.mkdtemp(prefix="video-window-",dir=args.evidence)).resolve()
    blank,disk=root/"blank.img",root/"desktop-video.img"
    provision(blank)
    guest=Minik(iso=args.iso,disk=blank,network=False,cpus=args.cpus)
    try:
        guest.until("minik> ")
        guest.halt()
    finally:guest.close()
    binary=root/"minikwm"
    subprocess.run(["x86_64-linux-gnu-objcopy","--strip-all",args.binary,binary],check=True)
    additions=[
        f"/data/minikwm={binary}",f"/data/earth.mpg={args.clip.resolve()}",
        f"/data/mono-large.bin={ROOT/'apps/assets/mono-large.bin'}",
        f"/data/inter-gray-32.bin={ROOT/'apps/assets/inter-gray-32.bin'}",
        f"/data/PL-MPEG-NOTICE={ROOT/'apps/media/NOTICE'}",
    ]
    source="/data/earth.mpg"
    credit="NASA"
    if args.fast_clip:
        additions.append(f"/data/earth-fast.mpg={args.fast_clip.resolve()}")
        source="/data/earth-fast.mpg"
        credit="NASA-12x"
    upgrade(blank,disk,version=4,additions=additions)
    guest=Minik(iso=args.iso,disk=disk,network=False,cpus=args.cpus,qmp=root/"qmp.sock")
    qmp=None
    try:
        guest.until("minik> ")
        baseline=free_pages(guest.command("mem"))
        qmp=Monitor(root/"qmp.sock")
        launch=f"/data/minikwm --desktop-profile --loop --media-credit {credit} video {source}"
        send(guest,launch+" --trace")
        loaded=guest.until("video: loaded",timeout=180)+guest.until("\n",timeout=180)
        contains(loaded,"RGB24; native window; audio unsupported")
        guest.until("memory stage=video-loaded",timeout=180)
        guest.until("video: loop restarted natively",timeout=180)
        key(qmp,"p")
        paused=guest.until("video: state=Paused",timeout=180)
        samples=frame(guest)
        assert len(samples)==3,paused
        image=screenshot(qmp,root/"01-video-in-desktop.ppm")
        assert image[:2]==(1280,800)
        for _,x,y,r,g,b in samples:
            assert pixel(image,x,y)==(r,g,b),(x,y,pixel(image,x,y),(r,g,b))
        assert pixel(image,120,145)==(8,11,18), "real letterbox inside window"
        assert pixel(image,110,98)!=(8,11,18), "native title bar, not a competing framebuffer app"
        move(qmp,560-640,595-400)
        mouse(qmp,button=True)
        mouse(qmp,button=False)
        guest.until("video: state=Paused time=4000",timeout=180)
        seek_samples=frame(guest)
        sought=screenshot(qmp,root/"02-video-native-seek.ppm")
        for _,x,y,r,g,b in seek_samples:
            assert pixel(sought,x,y)==(r,g,b),(x,y,pixel(sought,x,y),(r,g,b))
        # Restart, then pause again; native frames and controls remain in this one app window.
        key(qmp,"r")
        guest.until("video: state=Playing",timeout=180)
        frame(guest)
        key(qmp,"p")
        guest.until("video: state=Paused",timeout=180)
        frame(guest)
        # Drag the existing title through PS/2, not a separate player display process.
        move(qmp,240-560,112-595)
        mouse(qmp,button=True)
        mouse(qmp,dx=40,dy=24)
        moved_frame=guest.until("at=326,380",timeout=180)+guest.until("minikwm: repaint complete",timeout=180)
        moved_samples=[tuple(map(int,sample)) for sample in re.findall(
            r"video: sample time=(\d+) at=(\d+),(\d+) rgb=(\d+),(\d+),(\d+)",moved_frame)[-3:]]
        assert len(moved_samples)==3,moved_frame
        mouse(qmp,button=False)
        moved=guest.until("window=140,120",timeout=180)
        contains(moved,"focus=2")
        moved_image=screenshot(qmp,root/"03-video-window-dragged.ppm")
        for _,x,y,r,g,b in moved_samples:
            assert pixel(moved_image,x,y)==(r,g,b),(x,y,pixel(moved_image,x,y),(r,g,b))
        # Actual relative PS/2 movement while the real decoder continues playing.
        key(qmp,"p")
        guest.until("video: state=Playing",timeout=180)
        frame(guest)
        move(qmp,620,64)
        guest.until("minikwm: cursor=900,200",timeout=180)
        frame(guest)
        moving=screenshot(qmp,root/"04-playing-cursor.ppm")
        assert pixel(moving,900,200)==(4,18,27),pixel(moving,900,200)
        assert pixel(moving,901,204)==(255,255,255),pixel(moving,901,204)
        key(qmp,"f10")
        stopped=guest.until("minik> ",timeout=180)
        contains(stopped,"display: released")
        assert free_pages(guest.command("mem"))==baseline
        send(guest,launch)
        cycle=guest.until("video: cycle ",timeout=180)+guest.until("\n",timeout=180)
        duration,decoded,presented,dropped,late=map(int,re.search(
            r"duration=(\d+) decoded=(\d+) presented=(\d+) dropped=(\d+) max_late=(\d+)",cycle).groups())
        assert presented*1000>=18*duration,(duration,decoded,presented,dropped,late)
        assert late<1000,(duration,decoded,presented,dropped,late)
        key(qmp,"f10")
        guest.until("minik> ",timeout=180)
        assert free_pages(guest.command("mem"))==baseline
        # Ship a stopped, normally-playing, non-trace demo pair for a NEW private viewer.
        # Its saved image contains the production WM and authorized source, never a live user disk.
        guest.halt()
        result={"clip_bytes":args.clip.stat().st_size,"native_dimensions":[1280,800],
            "decoded_frame_pixels":"3 borrowed RGB24 samples exactly match real QEMU scanout",
            "frontend":"Video window in shared desktop; play/pause/restart/letterbox/title-drag/F10",
            "audio":"unsupported, explicitly reported","cpus":args.cpus,
            "cleanup":"native free-page baseline restored",
            "stopped_disk":str(disk),"iso":str(args.iso.resolve()),
            "launch":"/data/minikwm --desktop-profile --loop --media-credit NASA video /data/earth.mpg"}
        result["launch"]=launch
        result["credit"]=credit
        result["seek"]="actual native progress click seeks4000ms; decoded pixels still match scanout"
        result["loop"]="natural EOF restarts natively, without host key injection"
        result["production_without_trace"]={"duration_ms":duration,"decoded":decoded,"presented":presented,
            "dropped":dropped,"max_lateness_ms":late,"average_presented_fps":presented*1000/duration}
        (root/"results.json").write_text(json.dumps(result,indent=2))
        print(json.dumps({"evidence":str(root),**result},indent=2))
    finally:
        if qmp:qmp.socket.close()
        (root/"guest.log").write_bytes(guest.transcript)
        guest.close()


if __name__=="__main__":main()
