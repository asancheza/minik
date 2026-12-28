#!/usr/bin/env python3
"""Private native Notes persistence/input/HiDPI proof; never opens live disks."""
import argparse
import hashlib
import json
from pathlib import Path
import runpy
import subprocess
import tempfile
import time
from smoke import Minik, ROOT, contains, free_pages
from minikwm import Monitor, move, mouse, screenshot, send, provision, upgrade, pixel

terminal = runpy.run_path(str(ROOT / "tools/graphical-terminal.py"))
keys, text = terminal["keys"], terminal["text"]

def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--iso", type=Path, required=True)
    p.add_argument("--binary", type=Path, required=True)
    p.add_argument("--evidence", type=Path, required=True)
    p.add_argument("--cpus", type=int, choices=(2, 4), default=2)
    p.add_argument("--scale", type=int, choices=(1, 2), default=1)
    p.add_argument("--error", choices=("readonly", "corrupt"))
    p.add_argument("--apps",type=int,default=10)
    a = p.parse_args()
    a.evidence.mkdir(parents=True, exist_ok=True)
    root = Path(tempfile.mkdtemp(prefix="notes-", dir=a.evidence)).resolve()
    blank, disk, binary = root/"blank.img", root/"desktop.img", root/"minikwm"
    subprocess.run(["x86_64-linux-gnu-objcopy", "--strip-all", a.binary, binary], check=True)
    assert binary.stat().st_size < 1024*1024
    qargs = ["-vga", "std", "-global", "VGA.vgamem_mb=32",
             "-global", "VGA.xres=2560", "-global", "VGA.yres=1600"] if a.scale == 2 else []
    provision(blank)
    g = Minik(iso=a.iso, disk=blank, network=False, cpus=a.cpus, qemu_args=qargs)
    try:
        g.until("minik> ", timeout=90); g.halt()
    finally: g.close()
    legacy=root/"legacy"; legacy.write_text("[ ] Keep this console task\n")
    seed=root/"seed"; seed.write_text("MNOTE1\n0 0 1798290000\nTravel plans\nFirst line\n"+"A"*140+"\nhidden-search-word\n")
    other=root/"other"; other.write_text("MNOTE1\n1 0 1798289000\nQuick idea\nA different note.\n")
    if a.error=="corrupt": seed.write_text("MNOTE1\n0 9 0\nInvalid\nDo not overwrite this corrupt record.\n")
    upgrade(blank,disk,version=4,additions=[
        f"/data/minikwm={binary}",f"/data/notes.db={legacy}",
        f"/data/desktop-notes/seed.mnote={seed}",f"/data/desktop-notes/other.mnote={other}",
        f"/data/mono-large.bin={ROOT/'apps/assets/mono-large.bin'}",
        f"/data/inter-gray-32.bin={ROOT/'apps/assets/inter-gray-32.bin'}",
        f"/data/INTER-LICENSE={ROOT/'apps/assets/INTER-LICENSE'}",
        f"/data/DEJAVU-LICENSE={ROOT/'apps/assets/DEJAVU-LICENSE'}"])
    before=hashlib.sha256(disk.read_bytes()).hexdigest()
    g=Minik(iso=a.iso,disk=disk,network=False,cpus=a.cpus,qmp=root/"qmp.sock",qemu_args=qargs,
            disk_options=",readonly=on" if a.error=="readonly" else "")
    q=None
    position=[640,400]
    def click(x,y):
        move(q,(x-position[0])*a.scale,(y-position[1])*a.scale);position[:]=[x,y]
        mouse(q,button=True);mouse(q,button=False)
    def ready():
        g.until("minikwm: repaint complete",timeout=120)
    def image(name):
        im=screenshot(q,root/f"{name}.ppm")
        assert im[:2]==(1280*a.scale,800*a.scale)
        return im
    def open_notes():
        position[:]=[640,400]
        send(g,"/data/minikwm --loop apps --trace"+(" --desktop-profile --scale 2" if a.scale==2 else ""))
        g.until("(ESC exits)",timeout=120)
        grid_h=340+((a.apps+3)//4-2)*118
        click(556,(800-grid_h)//2+52+236+51)
        g.until("applications: opened Notes",timeout=120);ready()
    def close_wm():
        keys(q,"f10");g.until("minik> ",timeout=120)
    def glyphs(im, word, left, top):
        # Actual Inter physical atlas, never viewer scaling or estimated pixels.
        atlas=(ROOT/"apps/assets"/("inter-gray.bin" if a.scale==1 else "inter-gray-32.bin")).read_bytes()
        advances=(ROOT/"apps/assets/inter-gray.bin").read_bytes()[:95]
        data=atlas[95:] if a.scale==1 else atlas
        size=20*a.scale; xpos=0
        canvas={}
        for char in word.encode():
            for yy in range(size):
                for xx in range(size):
                    at=(char-32)*size*size+yy*size+xx
                    alpha=((data[at//2]>>(4 if at%2==0 else 0))&15)*17
                    pos=(xpos+xx,yy)
                    bg=canvas.get(pos,(32,35,34))
                    canvas[pos]=tuple((b*(255-alpha)+f*alpha+127)//255 for b,f in zip(bg,(238,234,225)))
            xpos+=advances[char-32]*a.scale
        assert any(v!=(32,35,34) for v in canvas.values())
        for (xx,yy),expected in canvas.items():
            assert pixel(im,left*a.scale+xx,top*a.scale+yy)==expected, (xx,yy,expected,pixel(im,left*a.scale+xx,top*a.scale+yy))
    try:
        g.until("minik> ",timeout=90); baseline=free_pages(g.command("mem"));initial_baseline=baseline
        q=Monitor(root/"qmp.sock");open_notes();image("notes-three-columns")
        if a.error:
            if a.error=="readonly":
                keys(q,"ctrl","n");text(q,"Draft");keys(q,"ret");text(q,"Keep me")
                keys(q,"ctrl","s");g.until("notes: operation failed",timeout=120);ready()
                image("notes-real-readonly-error")
                keys(q,"f10");g.until("notes: operation failed",timeout=120);ready()
                image("notes-readonly-exit-retains-draft")
                click(608,128);g.until("confirm=2",timeout=120);ready()
                keys(q,"ret");g.until("active=false",timeout=120);ready()
            else: image("notes-real-corrupt-error")
            close_wm()
        else:
            click(350,230);g.until("active=true",timeout=120);ready()
            glyphs(image("notes-real-proportional-text"),"First line",544,240)
            keys(q,"ctrl","f");text(q,"hidden");g.until("visible=1",timeout=120);ready()
            image("notes-full-body-search")
            keys(q,"ctrl","n");text(q,"Desktop Plan");keys(q,"ret")
            text(q,"First line\nSecond line");keys(q,"ctrl","s")
            g.until("notes-ui: saved bytes=22 folder=0",timeout=120);ready()
            glyphs(image("notes-created-saved"),"First line",544,240)
            click(462,128);g.until("notes-ui: saved bytes=22 folder=0",timeout=120);ready();image("notes-pinned")
            click(536,128);g.until("confirm=1 visible=3",timeout=120);ready();image("notes-trash-confirm")
            keys(q,"esc");g.until("confirm=0 visible=3",timeout=120);ready()
            click(536,128);g.until("confirm=1 visible=3",timeout=120);ready();keys(q,"ret")
            g.until("notes-ui: saved bytes=22 folder=2",timeout=120);ready()
            click(176,379);g.until("folder=Some(2)",timeout=120);ready();image("notes-recently-deleted")
            click(536,128);g.until("notes-ui: saved bytes=22 folder=0",timeout=120);ready()
            image("notes-restored")
            click(120,84);g.until("notes-ui: closed; saved",timeout=120);ready()
            dock_x=(1280-((a.apps+1)*76+24))//2
            click(dock_x+12+10*76+32,708);g.until("applications: opened Notes existing=false",timeout=120);ready()
            image("notes-reopened-from-disk")
            close_wm()
            records=g.command("ls /data/desktop-notes");contains(records,".mnote")
            for name in ["seed.mnote","other.mnote"]:
                contains(g.command(f"cat /data/desktop-notes/{name}"),(seed if name=="seed.mnote" else other).read_text())
            names=[line.strip().split()[0] for line in records.splitlines() if line.strip().startswith("note-") and ".mnote" in line]
            assert names,records
            saved=g.command(f"cat /data/desktop-notes/{names[0]}")
            contains(saved,"Desktop Plan\nFirst line\nSecond line")
            open_notes();image("notes-process-reopen-persisted");close_wm()
            assert "notes: cleanup failed" not in g.transcript.decode(errors="replace")
            assert free_pages(g.command("mem"))==baseline
            g.halt();q.socket.close();q=None;g.close()
            (root/"before-reboot.log").write_bytes(g.transcript)
            g=Minik(iso=a.iso,disk=disk,network=False,cpus=a.cpus,qmp=root/"qmp.sock",qemu_args=qargs)
            position[:]=[640,400]
            g.until("minik> ",timeout=90)
            baseline=free_pages(g.command("mem"))
            q=Monitor(root/"qmp.sock")
            open_notes();click(350,230)
            g.until("active=true",timeout=120);ready()
            glyphs(image("notes-real-reboot-persisted"),"First line",544,240)
            close_wm()
        contains(g.command("cat /data/notes.db"),legacy.read_text())
        final=free_pages(g.command("mem"));assert final==baseline
        g.halt()
        if a.error: assert hashlib.sha256(disk.read_bytes()).hexdigest()==before, "failed Notes must not mutate source disk"
        result=dict(cpus=a.cpus,physical=[1280*a.scale,800*a.scale],error=a.error,initial_baseline_free=initial_baseline,baseline_free=baseline,
                    final_free=final,binary_bytes=binary.stat().st_size,binary_sha256=hashlib.sha256(binary.read_bytes()).hexdigest(),
                    legacy_unchanged=True,real_persistence=not a.error,reboot_persistence=not a.error,physical_inter=not a.error)
        (root/"proof.json").write_text(json.dumps(result,indent=2)+"\n");print("PASS",result,root)
    except Exception:
        print(g.transcript.decode(errors="replace")[-24000:]);raise
    finally:
        if q:q.socket.close()
        g.close();(root/"serial.log").write_bytes(g.transcript)
if __name__=="__main__": main()
