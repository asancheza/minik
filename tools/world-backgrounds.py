#!/usr/bin/env python3
"""Real private QEMU/PS2 world-photograph proof, no screenshot painting."""
import argparse
import hashlib
import json
import re
import tempfile
import time
from pathlib import Path
from minikwm import Monitor, provision, upgrade, screenshot, send, move, mouse, key, pixel
from smoke import Minik, ROOT, contains, free_pages

def crop(image, scale):
    w,h,rgb=image
    return b"".join(rgb[(y*w+1080*scale)*3:(y*w+1240*scale)*3]
                    for y in range(685*scale,715*scale))

def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso",type=Path,required=True)
    parser.add_argument("--binary",type=Path,required=True)
    parser.add_argument("--cpus",type=int,choices=(2,4),default=2)
    parser.add_argument("--scale",type=int,choices=(1,2),default=1)
    parser.add_argument("--first",action="store_true")
    parser.add_argument("--profile",type=int,choices=(512,2048),default=512)
    parser.add_argument("--case",choices=("normal","readonly","invalid","oversized","transparent","corrupt","guard"),default="normal")
    parser.add_argument("--cold",action="store_true")
    args=parser.parse_args()
    base=ROOT/"build/world-proof"
    base.mkdir(parents=True,exist_ok=True)
    root=Path(tempfile.mkdtemp(prefix=f"world-{args.scale}-{args.cpus}-{args.profile}-",dir=base)).resolve()
    blank,disk=root/"blank.img",root/"world.img"
    provision(blank)
    g=Minik(iso=args.iso,disk=blank,network=False,cpus=args.cpus)
    try:
        g.until("minik> ",timeout=120)
        g.halt()
    finally:
        g.close()
    prefs=root/"desktop.prefs"
    prefs.write_bytes(b"MDP3\0\0\xff\0\n" if args.case=="corrupt" else b"MDP3\0\0\x07\0\n")
    bad=root/"invalid.jpg"
    if args.case=="invalid":bad.write_bytes(b"not a JPEG")
    if args.case=="oversized":bad.write_bytes(b"\0"*65537)
    if args.case=="transparent":bad.write_bytes((ROOT/"apps/image/fixtures/corner-alpha.png").read_bytes())
    additions=[f"/data/minikwm={args.binary}",f"/data/desktop.prefs={prefs}"]
    for asset in sorted((ROOT/"apps/assets/world-backgrounds").iterdir()):
        replacement=bad if args.case in ("invalid","oversized","transparent") and asset.name=="alps.jpg" else asset
        additions.append(f"/data/world/{asset.name}={replacement}")
    for font in ["mono-large.bin","inter-gray-32.bin"]:
        additions.append(f"/data/{font}={ROOT/'apps/assets'/font}")
    upgrade(blank,disk,version=4,additions=additions)
    g=Minik(iso=args.iso,disk=disk,disk_options=",readonly=on" if args.case=="readonly" else "",
            network=False,cpus=args.cpus,qmp=root/"qmp.sock")
    qmp=None
    assert args.binary.stat().st_size <= 1024*1024
    result={"cpus":args.cpus,"scale":args.scale,"profile":args.profile,"case":args.case,
            "elf_bytes":args.binary.stat().st_size,
            "elf_sha256":hashlib.sha256(args.binary.read_bytes()).hexdigest(),
            "iso_sha256":hashlib.sha256(args.iso.read_bytes()).hexdigest()}
    try:
        g.until("minik> ",timeout=120)
        baseline=free_pages(g.command("mem"))
        profile=" --desktop-profile" if args.profile==2048 else ""
        send(g,f"/data/minikwm settings{profile} --scale {args.scale} --trace")
        if args.case=="guard":
            assert args.scale==2 and args.profile==512
            g.until("scale2 requires explicit --desktop-profile",timeout=120)
            g.until("minik> ",timeout=90)
            assert free_pages(g.command("mem"))==baseline
            g.halt()
            result.update(existing_scale2_guard=True,baseline=baseline,recovered=baseline)
            (root/"evidence.json").write_text(json.dumps(result,indent=2)+"\n")
            print(f"PASS preserved HiDPI guard {result}\nEvidence: {root}")
            return
        g.until("minikwm: ready",timeout=120)
        qmp=Monitor(root/"qmp.sock")
        first=screenshot(qmp,root/"01-fuji.ppm")
        assert (first[0],first[1])==((1280,800) if args.scale==1 else (2560,1600))
        result["first_background_sha256"]=hashlib.sha256(crop(first,args.scale)).hexdigest()
        time.sleep(1.5)
        assert crop(screenshot(qmp,root/"02-static.ppm"),args.scale)==crop(first,args.scale)
        if not args.first:
            pointer=[first[0]//2,first[1]//2]
            def await_action(marker,start):
                if marker.encode() not in g.transcript[start:]:g.until(marker,timeout=120)
            def point(x,y):
                target=[x*args.scale,y*args.scale]
                move(qmp,target[0]-pointer[0],target[1]-pointer[1])
                pointer[:]=target
            def click(x,y):
                start=len(g.transcript)
                point(x,y)
                mouse(qmp,button=True)
                g.until(f"world: input pointer={x},{y} buttons=1",timeout=120)
                g.until("minikwm: repaint complete",timeout=120)
                mouse(qmp,button=False)
                g.until(f"world: input pointer={x},{y} buttons=0",timeout=120)
                return start
            def stop():
                key(qmp,"f10")
                g.until("minikwm: stopped",timeout=120)
                g.until("minik> ",timeout=90)
                assert free_pages(g.command("mem"))==baseline
            if args.case=="normal":
                for x,y in ((72,60),(622,130),(122,480)):click(x,y)
                point(1250,780)
                g.until("world: input pointer=1250,780 buttons=0",timeout=120)
                g.until("minikwm: repaint complete",timeout=120)
                clean=screenshot(qmp,root/"clean-fuji.ppm")
                assert sum(a!=b for a,b in zip(clean[2],first[2]))>300000*args.scale**2
                click(596,724) # actual ten-item Dock Settings hitbox
            click(100,216)
            if args.case in ("readonly","invalid","oversized","transparent"):
                before=crop(screenshot(qmp,root/"failure-before.ppm"),args.scale)
                start=click(446,518)
                marker="Save failed; appearance restored" if args.case=="readonly" else "Photograph load failed:"
                await_action(marker,start)
                assert crop(screenshot(qmp,root/"failure-after.ppm"),args.scale)==before
                result.update(explicit_error=marker,previous_photo_retained=True)
                stop()
                send(g,f"/data/minikwm settings{profile} --scale {args.scale} --trace")
                g.until("world: restored photograph=3 motion=false",timeout=120)
                g.until("minikwm: ready",timeout=120)
                assert crop(screenshot(qmp,root/"failure-restart.ppm"),args.scale)==crop(first,args.scale)
                result["previous_preferences_preserved"]=True
                stop()
            elif args.case=="corrupt":
                assert b"Invalid desktop preferences" in g.transcript
                start=click(278,518)
                await_action("world: selected=3",start)
                repaired=crop(screenshot(qmp,root/"corrupt-repaired.ppm"),args.scale)
                assert repaired!=crop(first,args.scale)
                stop()
                send(g,f"/data/minikwm settings{profile} --scale {args.scale} --trace")
                g.until("world: restored photograph=3 motion=false",timeout=120)
                g.until("minikwm: ready",timeout=120)
                assert crop(screenshot(qmp,root/"corrupt-restart.ppm"),args.scale)==repaired
                result["corrupt_preferences_explicit_and_manual_repair"]=True
                stop()
            else:
                previous=crop(first,args.scale)
                selected=[]
                for index in range(6):
                    start=click(278+index%3*168,518+index//3*74)
                    await_action(f"world: selected={index+3}",start)
                    image=screenshot(qmp,root/f"photo-{index+3}.ppm")
                    current=crop(image,args.scale)
                    if index:assert current!=previous,"selection must change photo pixels"
                    previous=current
                    selected.append(hashlib.sha256(current).hexdigest())
                decoded=g.transcript.count(b"world: JPEG-decoded")
                start=click(300,470)
                await_action("preferences: saved background=8",start)
                g.until("world: animated phase=",timeout=120)
                g.until("minikwm: repaint complete",timeout=120)
                moving1=crop(screenshot(qmp,root/"motion-1.ppm"),args.scale)
                for _ in range(8):
                    g.until("world: animated phase=",timeout=120)
                    g.until("minikwm: repaint complete",timeout=120)
                moving2=crop(screenshot(qmp,root/"motion-2.ppm"),args.scale)
                assert moving1!=moving2,"motion must change photo pixels, not clocks"
                assert g.transcript.count(b"world: JPEG-decoded")==decoded,"motion must not re-decode"
                def drag(photo):
                    point(260,60)
                    mouse(qmp,button=True)
                    g.until("world: input pointer=260,60 buttons=1 settings-window=30,40 drag=true",timeout=120)
                    held=crop(screenshot(qmp,root/f"drag-{photo}-held.ppm"),args.scale)
                    started=time.monotonic()
                    mouse(qmp,dx=30*args.scale,dy=20*args.scale,button=True)
                    pointer[0]+=30*args.scale;pointer[1]+=20*args.scale
                    g.until("world: input pointer=290,80 buttons=1 settings-window=60,60 drag=true",timeout=120)
                    g.until("minikwm: repaint complete",timeout=120)
                    elapsed=time.monotonic()-started
                    moved_frame=screenshot(qmp,root/f"drag-{photo}-moved.ppm")
                    assert pixel(moved_frame,160*args.scale,64*args.scale)==(54,55,64)
                    moved=crop(moved_frame,args.scale)
                    if photo:
                        assert moved==held,"held drag must pause actual photo"
                        time.sleep(2)
                        assert crop(screenshot(qmp,root/"drag-photo-paused.ppm"),args.scale)==held
                    mouse(qmp,dx=-30*args.scale,dy=-20*args.scale,button=True)
                    pointer[0]-=30*args.scale;pointer[1]-=20*args.scale
                    g.until("world: input pointer=260,60 buttons=1 settings-window=30,40 drag=true",timeout=120)
                    g.until("minikwm: repaint complete",timeout=120)
                    mouse(qmp,button=False)
                    g.until("world: input pointer=260,60 buttons=0",timeout=120)
                    return elapsed
                photo_drag=drag(True)
                start=click(300,432)
                await_action("world: selected=0",start)
                original_drag=drag(False)
                assert photo_drag<=original_drag+0.25,(photo_drag,original_drag)
                for original in (1,2):
                    start=click(300,432)
                    await_action(f"world: selected={original}",start)
                start=click(614,592)
                await_action("world: selected=8",start)
                start=click(300,470)
                await_action("preferences: saved background=8",start)
                stopped=crop(screenshot(qmp,root/"paused-1.ppm"),args.scale)
                time.sleep(2)
                assert crop(screenshot(qmp,root/"paused-2.ppm"),args.scale)==stopped
                start=click(300,280)
                await_action("preferences: saved background=8",start)
                assert crop(screenshot(qmp,root/"theme-light.ppm"),args.scale)==stopped
                for direction,target in (("right",1),("left",0)):
                    qmp.command("send-key",{"keys":[{"type":"qcode","data":code}
                        for code in ("ctrl","alt",direction)],"hold-time":30})
                    g.until(f"workspace: current={target+1} moving=false target={target+1}",timeout=120)
                    g.until("minikwm: repaint complete",timeout=120)
                    assert crop(screenshot(qmp,root/f"space-{target}.ppm"),args.scale)==stopped
                start=click(300,470)
                await_action("preferences: saved background=8",start)
                stop()
                saved_at=len(g.transcript)
                g.command("cat /data/desktop.prefs")
                # Native cat escapes binary control bytes, rather than emitting them.
                assert rb"MDP3\x01\x00\x11\x01"+b"\r\n" in g.transcript[saved_at:]
                send(g,f"/data/minikwm settings{profile} --scale {args.scale} --trace")
                g.until("world: restored photograph=8 motion=true",timeout=120)
                g.until("minikwm: ready",timeout=120)
                restarted=crop(screenshot(qmp,root/"restart-saved.ppm"),args.scale)
                assert hashlib.sha256(restarted).hexdigest()==selected[-1]
                g.until("world: animated phase=",timeout=120)
                g.until("minikwm: repaint complete",timeout=120)
                pointer[:]=[first[0]//2,first[1]//2]
                click(100,216)
                start=click(300,470)
                await_action("preferences: saved background=8",start)
                stop()
                result.update(selected_photo_hashes=selected,motion_changed_bytes=sum(a!=b for a,b in zip(moving1,moving2)),
                              static_paused=True,drag_pause=True,photo_drag_seconds=photo_drag,
                              original_drag_seconds=original_drag,original_backgrounds=True,theme_preserved_photo=True,
                              saved_choice_motion_restarted=True,no_frame_redecode=True,spaces_preserved=True)
        else:
            key(qmp,"f10")
            g.until("minikwm: stopped",timeout=120)
            g.until("minik> ",timeout=90)
            assert free_pages(g.command("mem"))==baseline
        own=[int(n) for n in re.findall(rb"minikwm: process pid=\d+ owned=(\d+) name=minikwm",g.transcript)]
        own.extend(int(n) for n in re.findall(rb"world: [^\r\n]*?pid=\d+ owned=(\d+)",g.transcript))
        assert own and max(own)<args.profile
        assert result["elf_sha256"]==hashlib.sha256(args.binary.read_bytes()).hexdigest()
        assert result["iso_sha256"]==hashlib.sha256(args.iso.read_bytes()).hexdigest()
        result.update(peak_owned=max(own),headroom=args.profile-max(own),
                      aggregate_peak=max(map(int,re.findall(rb"aggregate-owned=(\d+)",g.transcript))),
                      iso_sha256=hashlib.sha256(args.iso.read_bytes()).hexdigest(),
                      elf_sha256=hashlib.sha256(args.binary.read_bytes()).hexdigest())
        result.update(baseline=baseline,recovered=baseline,elf_bytes=args.binary.stat().st_size)
        g.halt()
        if args.cold:
            assert args.case=="normal" and not args.first
            history=bytes(g.transcript)
            qmp.close();qmp=None;g.close()
            g=Minik(iso=args.iso,disk=disk,network=False,cpus=args.cpus,qmp=root/"cold-qmp.sock")
            g.transcript.extend(history)
            g.until("minik> ",timeout=120)
            cold_baseline=free_pages(g.command("mem"))
            send(g,f"/data/minikwm settings{profile} --scale {args.scale} --trace")
            g.until("world: restored photograph=8 motion=false",timeout=120)
            g.until("minikwm: ready",timeout=120)
            qmp=Monitor(root/"cold-qmp.sock")
            cold=crop(screenshot(qmp,root/"cold-boot-saved.ppm"),args.scale)
            assert hashlib.sha256(cold).hexdigest()==selected[-1]
            key(qmp,"f10")
            g.until("minikwm: stopped",timeout=120);g.until("minik> ",timeout=120)
            assert free_pages(g.command("mem"))==cold_baseline
            g.halt()
            result.update(cold_boot_saved_choice=True,cold_baseline=cold_baseline,cold_recovered=cold_baseline)
        (root/"evidence.json").write_text(json.dumps(result,indent=2)+"\n")
        print(f"PASS native world backgrounds {result}\nEvidence: {root}")
    finally:
        if qmp:qmp.close()
        (root/"serial.log").write_bytes(g.transcript)
        g.close()

if __name__=="__main__":
    main()
