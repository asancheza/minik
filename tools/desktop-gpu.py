#!/usr/bin/env python3
"""Modern WM native VirGL readback/input proof on an exclusively created private disk."""
import argparse
import json
import os
from pathlib import Path
import re
import runpy
import subprocess
import tempfile
import time

from smoke import Minik, ROOT, contains, free_pages
from minikwm import Monitor, key, move, mouse, screenshot, send

provision=runpy.run_path(str(ROOT/"tools/disk-image.py"))["provision"]
upgrade=runpy.run_path(str(ROOT/"tools/upgrade-image.py"))["upgrade"]
visible=runpy.run_path(str(ROOT/"tools/desktop-visible-output.py"))


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--iso",type=Path,required=True)
    p.add_argument("--binary",type=Path,required=True)
    p.add_argument("--evidence",type=Path,required=True)
    p.add_argument("--cpus",type=int,choices=(2,4),default=2)
    args=p.parse_args()
    args.evidence.mkdir(parents=True,exist_ok=True)
    root=Path(tempfile.mkdtemp(prefix="gpu-desktop-",dir=args.evidence)).resolve()
    blank,disk=root/"blank.img",root/"desktop.img"
    provision(blank)
    guest=Minik(iso=args.iso,disk=blank,network=False,cpus=args.cpus)
    try:
        guest.until("minik> ")
        guest.halt()
    finally:
        guest.close()
    binary=root/"minikwm"
    subprocess.run(["x86_64-linux-gnu-objcopy","--strip-all",args.binary,binary],check=True)
    upgrade(blank,disk,version=4,additions=[
        f"/data/minikwm={binary}",
        f"/data/mono-large.bin={ROOT/'apps/assets/mono-large.bin'}",
        f"/data/inter-gray-32.bin={ROOT/'apps/assets/inter-gray-32.bin'}",
        f"/data/dusk.mwp={ROOT/'apps/assets/dusk-2560.mwp'}",
    ])
    guest=Minik(iso=args.iso,disk=disk,network=False,cpus=args.cpus,qmp=root/"qmp.sock",
                qemu_args=["-vga","none","-device","virtio-vga-gl","-display","gtk,gl=on"])
    qmp=None
    try:
        boot=guest.until("minik> ")
        contains(boot,"gpu: VirGL v1 BGRA sampler/render supported")
        baseline=free_pages(guest.command("mem"))
        qmp=Monitor(root/"qmp.sock")
        send(guest,"/data/minikwm --trace --gpu --scale 2 --desktop-profile --wallpaper /data/dusk.mwp settings")
        ready=guest.until("(ESC exits)",timeout=300)
        contains(ready,"VirGL native scanout 2560x1600")
        contains(ready,"native GPU menu/window/cursor pixels verified")
        contains(ready,"scale=2 logical=1280x800 native-font=32px")
        layer_counts = [int(value) for value in re.findall(r"wm: gpu-present layers=(\d+)", ready)]
        assert layer_counts and max(layer_counts) >= 3, "no independent window GPU submission"
        # This is the GTK window actually presented on our private Xvfb, not
        # virgl resource readback and not QMP's black CPU shadow framebuffer.
        initial_visible, visible_counts, _ = visible["await_presented"](root/"gpu-visible-before.ppm")
        owned=re.search(r"process pid=\d+ owned=(\d+) name=minikwm \(syscall193\)",ready)
        assert owned,ready
        # Actual PS/2 input changes settings, followed by a GPU-fenced repaint.
        move(qmp,(70-640)*2,(238-400)*2)
        mouse(qmp,button=True)
        mouse(qmp,button=False)
        guest.until("pointer=70,238 buttons=0",timeout=300)
        guest.until("minikwm: repaint complete",timeout=300)
        _, _, changed_pixels = visible["await_presented"](root/"gpu-visible-after-input.ppm", initial_visible)
        move(qmp,600,140)
        mouse(qmp,button=True)
        mouse(qmp,button=False)
        guest.until("Preferences saved and flushed",timeout=300)
        guest.until("minikwm: repaint complete",timeout=300)
        key(qmp,"f10")
        released=guest.until("minik> ",timeout=120)
        contains(released,"gpu: compositor released")
        assert free_pages(guest.command("mem"))==baseline
        contains(guest.command("cat /data/desktop.prefs"),"MDP1")
        # A new CPU launch uses the original physical Limine mode, never the GPU's size.
        send(guest,"/data/minikwm settings")
        ready_cpu=guest.until("(ESC exits)",timeout=120)
        mode=re.search(r"ready (\d+)x(\d+)",ready_cpu)
        assert mode and tuple(map(int,mode.groups()))!=(2560,1600)
        image=screenshot(qmp,root/"cpu-after-gpu.ppm")
        assert image[:2]==tuple(map(int,mode.groups()))
        cpu_palette_counts = visible["require_minik_pixels"](image)
        key(qmp,"f10")
        guest.until("minik> ",timeout=120)
        assert free_pages(guest.command("mem"))==baseline
        trace = guest.transcript.decode(errors="replace")
        paints = []
        for line in trace.splitlines():
            if "wm: paint-end " not in line:
                continue
            fields = dict(re.findall(r"([\w-]+)=(\d+)", line))
            paints.append({key: int(value) for key, value in fields.items()})
        results={"native_gpu_scanout":[2560,1600],"scale":2,
                 "gpu_pixels":"menu/window/cursor readback checked by native WM",
                 "input":"native PS/2 Settings change and persistent flush",
                 "composition":"independent retained backdrop/window/foreground GPU layers",
                 "gpu_layers_submitted":max(layer_counts),
                 "visible_output":"actual GTK presented pixels captured from private Xvfb; not resource readback",
                 "visible_window_palette_counts":visible_counts,
                 "visible_pixels_changed_after_input":changed_pixels,
                 "cpu_fallback_window_palette_counts":cpu_palette_counts,
                 "paint_trace":paints,
                 "timing_scope":"guest input dequeue to fenced present; not physical input arrival",
                 "submission_scope":"spans-ok counts successful block upload syscalls, not all syscalls",
                 "owned_pages_syscall193":int(owned[1]),"cpus":args.cpus,
                 "cleanup":"free-page baseline restored; original CPU scanout restored",
                 "physical_host_gpu":"UNVERIFIED; software VirGL test only"}
        (root/"results.json").write_text(json.dumps(results,indent=2))
        guest.halt()
        print(json.dumps({"evidence":str(root),**results},indent=2))
    finally:
        if qmp:qmp.socket.close()
        (root/"guest.log").write_bytes(guest.transcript)
        guest.close()


if __name__=="__main__":
    os.environ["DISPLAY"]=":99"
    os.environ["LIBGL_ALWAYS_SOFTWARE"]="1"
    server=subprocess.Popen(["Xvfb",":99","-screen","0","1280x800x24"],
                            stdout=subprocess.DEVNULL,stderr=subprocess.PIPE)
    try:
        time.sleep(1)
        if server.poll() is not None:
            raise RuntimeError(server.stderr.read().decode())
        main()
    finally:
        server.terminate()
        server.wait(timeout=10)
        server.stderr.close()
