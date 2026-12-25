#!/usr/bin/env python3
"""Compare native WM own frames using syscall193/top, never an aggregate/global delta."""
import argparse
import json
from pathlib import Path
import re
import runpy
import subprocess
import tempfile
import time

from smoke import Minik, ROOT, contains, free_pages
from minikwm import Monitor, provision, upgrade, send

browser = runpy.run_path(str(ROOT/"tools/graphical-browser.py"))
Fixture,key,text,drain = (browser[n] for n in ("Fixture","key","text","drain"))


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso",type=Path,required=True)
    parser.add_argument("--binary",type=Path,required=True)
    parser.add_argument("--evidence",type=Path,required=True)
    parser.add_argument("--label",required=True)
    parser.add_argument("--tls",action="store_true")
    args=parser.parse_args()
    args.evidence.mkdir(parents=True,exist_ok=True)
    root=Path(tempfile.mkdtemp(prefix=f"budget-{args.label}-",dir=args.evidence)).resolve()
    blank,disk=root/"blank.img",root/"wm.img"
    provision(blank)
    guest=Minik(iso=args.iso,disk=blank,network=False,cpus=2)
    try:
        guest.until("minik> ",timeout=90)
        guest.halt()
    finally:
        guest.close()
    stripped=root/"wm.elf"
    subprocess.run(["x86_64-linux-gnu-objcopy","--strip-all",args.binary,stripped],check=True)
    upgrade(blank,disk,additions=[f"/data/minikwm={stripped}"])
    server=Fixture("valid" if args.tls else None)
    guest=Minik(iso=args.iso,disk=disk,cpus=2,qmp=root/"qmp.sock",
                capture=str(root.relative_to(ROOT/"build")/"network.pcap"))
    qmp=None
    try:
        guest.until("minik> ",timeout=90)
        baseline=free_pages(guest.command("mem"))
        send(guest,"/data/minikwm browser &")
        ready=guest.until("browser: ready",timeout=90)
        pid=int(re.search(r"display: acquired pid=(\d+)",ready)[1])
        qmp=Monitor(root/"qmp.sock")
        samples=[]

        def sample():
            drain(guest)
            output=guest.command("top",timeout=90)
            row=re.search(rf"^{pid} \d+ \d+ (\d+) .* minikwm$",output,re.M)
            assert row,output
            samples.append(int(row[1]))

        sample()
        text(qmp,f"{'https' if args.tls else 'http'}://10.0.2.2:{server.port}/start")
        key(qmp,"ret")
        guest.until("status=PAGE LOADED",timeout=90)
        sample()
        key(qmp,"ret")
        guest.until("status=PAGE LOADED",timeout=90)
        sample()
        key(qmp,"f10")
        guest.until("minikwm: stopped",timeout=90)
        time.sleep(0.3)
        drain(guest)
        assert free_pages(guest.command("mem"))==baseline
        assert server.requests==["/start","/dir/home","/dir/next?x=1&y=2"]
        result=dict(label=args.label,tls=args.tls,own_frames_syscall193=samples,
                    sampled_peak=max(samples),headroom=512-max(samples),elf_bytes=stripped.stat().st_size,
                    baseline_free=baseline,final_free=baseline,requests=server.requests)
        (root/"evidence.json").write_text(json.dumps(result,indent=2)+"\n")
        guest.halt()
        print(f"PASS native budget {result}\nEvidence: {root}")
    finally:
        if qmp:
            qmp.close()
        (root/"serial.log").write_bytes(guest.transcript)
        guest.close()
        server.close()


if __name__=="__main__":
    main()
