#!/usr/bin/env python3
"""Private native Files/Settings/HiDPI proof; never opens a live disk."""
import argparse
import json
from pathlib import Path
import re
import runpy
import subprocess
import tempfile
import time

from smoke import Minik, ROOT, contains, free_pages
from minikwm import Monitor, key, mouse, move, screenshot, pixel, send

provision = runpy.run_path(str(ROOT / "tools/disk-image.py"))["provision"]
upgrade = runpy.run_path(str(ROOT / "tools/upgrade-image.py"))["upgrade"]


def text(qmp, value):
    codes = {"/": "slash", ".": "dot", "-": "minus", " ": "spc"}
    for char in value:
        key(qmp, codes.get(char, char))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", type=Path, required=True)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--evidence", type=Path, required=True)
    parser.add_argument("--scale", type=int, choices=(1, 2), default=1)
    parser.add_argument("--cpus", type=int, choices=(2, 4), default=2)
    args = parser.parse_args()
    args.evidence.mkdir(parents=True, exist_ok=True)
    root = Path(tempfile.mkdtemp(prefix="desktop-", dir=args.evidence)).resolve()
    blank, disk = root / "blank.img", root / "desktop.img"
    provision(blank)
    guest = Minik(iso=args.iso, disk=blank, network=False, cpus=args.cpus)
    try:
        guest.until("minik> ")
        guest.halt()
    finally:
        (root / "format.log").write_bytes(guest.transcript)
        guest.close()
    binary = root / "minikwm"
    subprocess.run(["x86_64-linux-gnu-objcopy", "--strip-all", args.binary, binary], check=True)
    source = root / "note.txt"
    source.write_text("Real Files native copy/move/preview fixture.\n")
    additions = [f"/data/minikwm={binary}", f"/data/work/note.txt={source}",
                 f"/data/mono-large.bin={ROOT / 'apps/assets/mono-large.bin'}",
                 f"/data/inter-gray-32.bin={ROOT / 'apps/assets/inter-gray-32.bin'}",
                 f"/data/dusk.mwp={ROOT / 'apps/assets/dusk-2560.mwp'}",
                 f"/data/INTER-LICENSE={ROOT / 'apps/assets/INTER-LICENSE'}",
                 f"/data/DEJAVU-LICENSE={ROOT / 'apps/assets/DEJAVU-LICENSE'}",
                 f"/data/UI-ASSETS-NOTICE={ROOT / 'apps/assets/NOTICE.md'}"]
    upgrade(blank, disk, version=4, additions=additions)
    # Standard VGA's explicit 32MiB VRAM, not VirtIO's fixed legacy 8MiB.
    original = subprocess.Popen
    def launch(command, **kwargs):
        if command[0] == "qemu-system-x86_64":
            command = command[:1] + ["-vga", "std", "-global", "VGA.vgamem_mb=32"] + command[1:]
        return original(command, **kwargs)
    subprocess.Popen = launch
    guest = Minik(iso=args.iso, disk=disk, network=False, cpus=args.cpus, qmp=root / "qmp.sock")
    qmp = None
    result = {}
    profile = " --desktop-profile --wallpaper /data/dusk.mwp" if args.scale == 2 else ""
    command = f"/data/minikwm --trace --scale {args.scale}{profile}"
    try:
        guest.until("minik> ")
        baseline = free_pages(guest.command("mem"))
        qmp = Monitor(root / "qmp.sock")
        send(guest, command + " files")
        ready = guest.until("(ESC exits)", timeout=120)
        dimensions = re.search(r"ready (\d+)x(\d+) focus=1 pointer=(\d+),(\d+)", ready)
        assert dimensions, ready
        width, height, x, y = map(int, dimensions.groups())
        if args.scale == 2:
            assert (width, height) == (2560, 1600), ready
            contains(ready, "scale=2 logical=1280x800 native-font=32px")
        result["physical"] = [width, height]
        result["scale"] = args.scale
        initial = screenshot(qmp, root / "01-files.ppm")
        assert initial[:2] == (width, height)
        key(qmp, "slash")
        text(qmp, "/data/work")
        key(qmp, "ret")
        time.sleep(1)
        key(qmp, "ret")
        time.sleep(1)
        screenshot(qmp, root / "02-preview.ppm")
        key(qmp, "c")
        key(qmp, "v")
        text(qmp, "/data/work/copied.txt")
        key(qmp, "ret")
        guest.until("Operation saved.", timeout=60)
        key(qmp, "down")
        key(qmp, "x")
        key(qmp, "v")
        text(qmp, "/data/work/moved.txt")
        key(qmp, "ret")
        guest.until("Operation saved.", timeout=60)
        # Selection is clamped after refresh: moved.txt remains the selected second entry.
        key(qmp, "delete")
        guest.until("Enter confirms; Esc cancels", timeout=60)
        key(qmp, "esc")
        key(qmp, "delete")
        key(qmp, "ret")
        guest.until("Deleted and flushed", timeout=60)
        screenshot(qmp, root / "03-files-operations.ppm")
        key(qmp, "f10")
        guest.until("minik> ", timeout=60)
        contains(guest.command("cat /data/work/note.txt"), source.read_text().strip())
        contains(guest.command("ls /data/work"), "note.txt")
        assert "copied.txt" not in guest.command("ls /data/work")
        assert "moved.txt" not in guest.command("ls /data/work")
        assert free_pages(guest.command("mem")) == baseline
        result["native_file_operations"] = "preview/copy/move/delete-cancel/delete-confirm; source retained"
        send(guest, command + " settings")
        ready = guest.until("(ESC exits)", timeout=120)
        dimensions = re.search(r"pointer=(\d+),(\d+)", ready)
        x, y = map(int, dimensions.groups())
        scale = args.scale
        move(qmp, (70 - x) * scale, (238 - y) * scale)
        mouse(qmp, button=True)
        mouse(qmp, button=False)
        move(qmp, 300 * scale, 70 * scale)
        mouse(qmp, button=True)
        mouse(qmp, button=False)
        guest.until("Preferences saved and flushed", timeout=60)
        guest.until("minikwm: repaint complete", timeout=90)
        changed = screenshot(qmp, root / "04-settings-light.ppm")
        assert pixel(changed, 740 * scale, 400 * scale) == (0xf3, 0xf5, 0xf9)
        key(qmp, "f10")
        guest.until("minik> ", timeout=60)
        contains(guest.command("cat /data/desktop.prefs"), "MDP1")
        assert free_pages(guest.command("mem")) == baseline
        # A reboot also verifies storage durability, independent of PS/2 rearm timing.
        guest.halt()
        qmp.socket.close()
        qmp = None
        (root / "operations.log").write_bytes(guest.transcript)
        guest.close()
        guest = Minik(iso=args.iso,disk=disk,network=False,cpus=args.cpus,qmp=root / "reboot.sock")
        guest.until("minik> ")
        baseline=free_pages(guest.command("mem"))
        qmp=Monitor(root / "reboot.sock")
        send(guest, command + " settings")
        ready = guest.until("(ESC exits)", timeout=120)
        restored = screenshot(qmp, root / "05-settings-restored.ppm")
        assert pixel(restored, 740 * scale, 400 * scale) == (0xf3, 0xf5, 0xf9)
        if scale == 2:
            atlas=(ROOT / "apps/assets/inter-gray-32.bin").read_bytes()
            advance=(ROOT / "apps/assets/inter-gray.bin").read_bytes()[ord("S")-32]*2
            samples=0
            for yy in range(40):
                for xx in range(advance):
                    at=(ord("S")-32)*1600+yy*40+xx
                    alpha=((atlas[at//2]>>4) if at%2==0 else (atlas[at//2]&15))*17
                    if not alpha:
                        continue
                    background=(0x36,0x37,0x40)
                    expected=tuple((c*(255-alpha)+f*alpha+127)//255 for c,f in zip(background,(0xf1,0xf1,0xf5)))
                    assert pixel(restored,252+xx,146+yy)==expected, (xx,yy,alpha)
                    samples+=1
            assert samples>100
            result["physical_font_pixels"]=f"{samples} real32px Inter glyph samples match native scanout exactly"
        key(qmp, "f10")
        guest.until("minik> ", timeout=60)
        assert free_pages(guest.command("mem")) == baseline
        result["settings"] = "native preferences saved/flushed/reloaded; actual light surface pixels"
        send(guest,command+" mail")
        ready=guest.until("(ESC exits)",timeout=120)
        contains(ready,"mail: ready; no account connected")
        contains(ready,"focus=2")
        screenshot(qmp,root/"06-mail-unconfigured.ppm")
        move(qmp,(140-640)*scale,(160-400)*scale)
        mouse(qmp,button=True)
        mouse(qmp,button=False)
        guest.until("MissingConfiguration",timeout=90)
        guest.until("minikwm: repaint complete",timeout=90)
        key(qmp,"c")
        text(qmp,"reader")
        key(qmp,"tab")
        text(qmp,"subject")
        key(qmp,"tab")
        text(qmp,"plain body")
        key(qmp,"ret")
        guest.until("Enter confirms",timeout=90)
        key(qmp,"esc")
        screenshot(qmp,root/"07-mail-compose-cancelled.ppm")
        key(qmp,"f10")
        stopped=guest.until("minik> ",timeout=90)
        assert "Provider accepted" not in stopped
        assert free_pages(guest.command("mem"))==baseline
        result["mail_frontend"]="honest unconfigured account, native MissingConfiguration, composition/cancel, no fake send"
        result["cleanup"] = "all launch/close cycles returned physical free-page baseline"
        result["cpus"] = args.cpus
        (root / "results.json").write_text(json.dumps(result, indent=2))
        guest.halt()
        print(json.dumps({"evidence": str(root), **result}, indent=2))
    finally:
        if qmp:
            qmp.socket.close()
        (root / "guest.log").write_bytes(guest.transcript)
        guest.close()


if __name__ == "__main__":
    main()
