#!/usr/bin/env python3
"""Native legacy-browser HTTP/TLS/PS2 UI proof; separate web-engine integration owns CSS/JS."""
import argparse
import json
from pathlib import Path
import runpy
import subprocess
import tempfile
import time
import re

from smoke import Minik, ROOT, contains, free_pages
from minikwm import Monitor, provision, upgrade, screenshot, send, move, mouse, pixel

browser = runpy.run_path(str(ROOT / "tools/graphical-browser.py"))
Fixture, key, text, matches, glyphs = (browser[n] for n in ("Fixture","key","text","matches","glyphs"))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--evidence", type=Path, required=True)
    parser.add_argument("--cpus", type=int, choices=(2,4), default=2)
    parser.add_argument("--tls", action="store_true", help="requires separately built test-CA minikwm binary")
    args = parser.parse_args()
    args.evidence.mkdir(parents=True,exist_ok=True)
    root = Path(tempfile.mkdtemp(prefix=f"browser-{'tls' if args.tls else 'http'}-polish-{args.cpus}-",dir=args.evidence)).resolve()
    blank,disk = root/"blank.img",root/"browser.img"
    provision(blank)
    guest = Minik(iso=args.iso,disk=blank,network=False,cpus=args.cpus)
    try:
        guest.until("minik> ",timeout=90)
        guest.halt()
    finally:
        guest.close()
    binary=root/"minikwm.elf"
    subprocess.run(["x86_64-linux-gnu-objcopy","--strip-all",args.out/"minikwm",binary],check=True)
    upgrade(blank,disk,additions=[f"/data/minikwm={binary}"])
    server=Fixture("valid" if args.tls else None)
    guest=Minik(iso=args.iso,disk=disk,cpus=args.cpus,qmp=root/"qmp.sock",
                capture=str(root.relative_to(ROOT/"build")/"network.pcap"))
    qmp=None
    try:
        guest.until("minik> ",timeout=90)
        baseline=free_pages(guest.command("mem"))
        qmp=Monitor(root/"qmp.sock")
        send(guest,"/data/minikwm browser --trace")
        guest.until("browser: ready",timeout=90)
        text(qmp,f"{'https' if args.tls else 'http'}://10.0.2.2:{server.port}/start")
        key(qmp,"ret")
        guest.until("status=PAGE LOADED",timeout=90)
        time.sleep(0.5)
        home=screenshot(qmp,root/"01-http-home.ppm")
        font=glyphs()
        assert matches(home,"Native browser home",112,172,font)
        assert matches(home,"Readable & real page",112,181,font)
        assert matches(home,"[1:",112,199,font,(255,255,255),(22,123,128))
        assert server.requests[-2:]==["/start","/dir/home"]
        key(qmp,"ret")
        guest.until("status=PAGE LOADED",timeout=90)
        time.sleep(0.5)
        linked=screenshot(qmp,root/"02-http-link.ppm")
        assert matches(linked,"Relative native success",112,172,font)
        assert server.requests[-1]=="/dir/next?x=1&y=2"
        move(qmp,240-640,110-400)
        mouse(qmp,button=True)
        mouse(qmp,dx=30,dy=20)
        mouse(qmp,button=False)
        contains(guest.until("buttons=0 errors=0",timeout=90),"window=130,112")
        moved=screenshot(qmp,root/"03-moved-browser.ppm")
        assert matches(moved,"Relative native success",142,188,font)
        assert pixel(moved,220,119)==(0x36,0x37,0x40)
        move(qmp,150-270,132-130)
        mouse(qmp,button=True)
        contains(guest.until("minik> ",timeout=90),"minikwm: stopped")
        assert free_pages(guest.command("mem"))==baseline
        owned=[int(n) for n in re.findall(rb"owned=(\d+) name=minikwm ",guest.transcript)]
        assert len(owned)>=3 and max(owned)<=512, "need exact per-process ready/fetch owned-page samples"
        results=dict(cpus=args.cpus,baseline_free_pages=baseline,final_free_pages=baseline,
                     tls=args.tls,owned_samples=owned,peak_sampled_owned=max(owned),
                     minimum_headroom=512-max(owned),
                     requests=server.requests,proof="actual HTTP(S) redirect/link, ASCII glyph pixels, title drag, red exit")
        (root/"evidence.json").write_text(json.dumps(results,indent=2)+"\n")
        guest.halt()
        print(f"PASS native browser UI {results}\nEvidence: {root}")
    finally:
        if qmp:
            qmp.close()
        (root/"serial.log").write_bytes(guest.transcript)
        guest.close()
        server.close()


if __name__=="__main__":
    main()
