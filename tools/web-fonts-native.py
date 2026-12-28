#!/usr/bin/env python3
"""Exercise runtime font fetch, variable outlines, layout and reset in native QEMU."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import runpy
import socketserver
import subprocess
import tempfile
import threading

from commands import response
from smoke import Minik, ROOT, free_pages
from minikwm import Monitor, provision, upgrade, screenshot, send

helpers = runpy.run_path(str(ROOT / "tools/graphical-browser.py"))
key, text = helpers["key"], helpers["text"]

def page_pixels(image):
    width,_,pixels=image
    return b"".join(pixels[(y*width+112)*3:(y*width+900)*3] for y in range(172,300))

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", type=Path, required=True)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--font", type=Path)
    parser.add_argument("--live-url",help="Navigate normally to a real HTTPS page; never replay its fonts or HTML")
    parser.add_argument("--dictionary",type=Path,help="Generated build/minik-apps-*/out/brotli-dictionary.bin; discovered beside binary by default")
    parser.add_argument("--dictionary-mode",choices=["valid","missing","truncated","corrupt"],default="valid")
    parser.add_argument("--family", default="Manrope")
    parser.add_argument("--evidence", type=Path, required=True)
    parser.add_argument("--profile", action="store_true")
    parser.add_argument("--apple",action="store_true",help="Also fetch Apple's unchanged advertised font stylesheet over native HTTPS")
    parser.add_argument("--fit-only",action="store_true",help="Only test default-profile HTTPS admission, not glyph rendering")
    parser.add_argument("--reject-no-profile",action="store_true",help="Verify rich build rejects startup without --desktop-profile")
    args = parser.parse_args()
    if args.fit_only and (args.profile or not args.apple):
        parser.error("--fit-only requires --apple without --profile")
    if args.reject_no_profile and args.profile:
        parser.error("--reject-no-profile cannot use --profile")
    if args.live_url:
        if not args.profile or not args.live_url.startswith("https://"):
            parser.error("--live-url requires --profile and HTTPS")
    elif args.font is None:
        parser.error("--font is required for the local typography corpus")
    if args.dictionary_mode!="valid" and not args.profile:
        parser.error("dictionary rejection proof requires --profile to admit the decoder")
    args.evidence.mkdir(parents=True, exist_ok=True)
    root = Path(tempfile.mkdtemp(prefix="fonts-", dir=args.evidence)).resolve()
    font = args.font.read_bytes() if args.font else b""
    dictionaries = [args.dictionary] if args.dictionary else sorted(args.binary.parent.glob("build/minik-apps-*/out/brotli-dictionary.bin"))
    dictionary = dictionaries[-1] if dictionaries else None
    if args.profile:
        assert dictionary,"build-generated Brotli decoder resource missing"
        assert hashlib.sha256(dictionary.read_bytes()).hexdigest()=="20e42eb1b511c21806d4d227d07e5dd06877d8ce7b3a817f378f313653f35c70","invalid decoder dictionary"
    if args.dictionary_mode in ("truncated","corrupt"):
        content=dictionary.read_bytes()
        content=content[:-1] if args.dictionary_mode=="truncated" else bytes([content[0]^1])+content[1:]
        dictionary=root/"decoder-data.bin"
        dictionary.write_bytes(content)
    class Handler(socketserver.BaseRequestHandler):
        def handle(self):
            request = bytearray()
            self.request.settimeout(20)
            while b"\r\n\r\n" not in request:
                chunk = self.request.recv(1024)
                if not chunk:
                    return
                request.extend(chunk)
                assert len(request) <= 4096
            target = bytes(request).split(b" ", 2)[1].decode()
            self.server.requests.append(target)
            self.server.headers.append((target,bytes(request).decode()))
            if target == "/fonts/font.woff2":
                result = response(font, extra=b"Content-Type: font/woff2\r\n")
            elif target == "/oversized-page":
                result=response(b"<p>Rejected</p><!--"+b"x"*(257*1024)+b"-->",extra=b"Content-Type: text/html\r\n")
            elif target == "/css/redirect.css":
                result = response(b"", b"302 Found", b"Location: /fonts/site.css\r\n")
            elif target == "/fonts/site.css":
                result = response(
                    f"@font-face{{font-family:'{args.family}';font-weight:100 900;src:url('font.woff2') format('woff2')}}".encode(),
                    extra=b"Content-Type: text/css\r\n")
            elif target in ("/400", "/700", "/750", "/800", "/unused", "/spaces", "/fallback", "/generic", "/bad", "/malformed", "/again", "/apple", "/no-referrer", "/meta-no-referrer", "/weight-fallback"):
                weight = int(target[1:]) if target[1:].isdigit() else 400
                family = "monospace" if target == "/fallback" else args.family
                sheet = "" if target in ("/fallback","/generic") else "<link rel='stylesheet' href='/css/redirect.css'>"
                if target == "/bad":
                    sheet = f"<style>@font-face{{font-family:'{family}';src:url('/missing.woff2')}}</style>"
                if target == "/malformed":
                    sheet = f"<style>@font-face{{font-family:'{family}';src:url('/truncated.woff2') format('woff2')}}</style>"
                if target=="/weight-fallback":
                    weight=700
                    sheet=f"<style>@font-face{{font-family:'{family}';font-weight:400;src:url('/fonts/font.woff2') format('woff2')}}@font-face{{font-family:'{family}';font-weight:700;src:url('/missing.woff2') format('woff2')}}</style>"
                if target=="/meta-no-referrer":
                    sheet="<meta name='referrer' content='no-referrer'>"+sheet
                if target == "/apple":
                    family="SF Pro Display, SF Pro Text, sans-serif"
                    sheet="<link rel='stylesheet' href='https://www.apple.com/wss/fonts?families=SF+Pro,v3|SF+Pro+Icons,v3'>"
                if target=="/generic":
                    family="Missing Face, Helvetica, Arial, sans-serif"
                family_style=f"'{family}'" if target not in ("/apple","/generic") else family
                unused = ""
                if target == "/unused":
                    unused = ("<style>@font-face{font-family:Unused;src:url('/missing.woff2')}</style>"
                        "<div style='display:none'><p style='font-family:Unused'>WWWW</p></div>"
                        "<div style='visibility:hidden;font-family:Unused'>WWWW</div>"
                        "<span style='font-family:Unused'> \n\t </span>")
                tag = "pre" if target == "/spaces" else "p"
                label = "    " if target == "/spaces" else "iiiiWWWW"
                result = response(
                    f"{sheet}<{tag} style=\"font-family:{family_style};font-size:40.128px;font-weight:{weight};letter-spacing:-1.40448px;color:#112233\"><a href='/again'>{label}</a></{tag}>{unused}".encode(),
                    extra=b"Content-Type: text/html\r\n"+(b"Referrer-Policy: no-referrer\r\n" if target=="/no-referrer" else b""))
            elif target == "/truncated.woff2":
                result=response(font[:-1],extra=b"Content-Type: font/woff2\r\n")
            else:
                result = response(b"Missing", b"404 Not Found", b"Content-Type: font/woff2\r\n")
            self.request.sendall(result)
    server = socketserver.ThreadingTCPServer(("127.0.0.1", 0), Handler)
    server.daemon_threads = True
    server.requests = []
    server.headers = []
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    blank, disk = root / "blank.img", root / "browser.img"
    provision(blank)
    guest = Minik(iso=args.iso, disk=blank, network=False, cpus=2)
    try:
        guest.until("minik> ", timeout=90)
        guest.halt()
    finally:
        guest.close()
    binary = root / "minikwm.elf"
    subprocess.run(["x86_64-linux-gnu-objcopy", "--strip-all", args.binary, binary], check=True)
    additions=[f"/data/minikwm={binary}",
        f"/data/mono-large.bin={ROOT/'apps/assets/mono-large.bin'}",
        f"/data/inter-gray-32.bin={ROOT/'apps/assets/inter-gray-32.bin'}"]
    if args.profile and args.dictionary_mode!="missing":
        additions.append(f"/data/brotli-dictionary.bin={dictionary}")
    upgrade(blank,disk,additions=additions)
    guest = Minik(iso=args.iso, disk=disk, cpus=4 if args.profile else 2, qmp=root / "qmp.sock",
        capture=str(root.relative_to(ROOT / "build") / "network.pcap"))
    qmp = None
    result = {"font_sha256": hashlib.sha256(font).hexdigest() if args.font else None,
        "binary_sha256": hashlib.sha256(binary.read_bytes()).hexdigest(),
        "profile": args.profile,"dictionary_mode":args.dictionary_mode,"native_stack_bytes": 65536}
    try:
        guest.until("minik> ", timeout=90)
        baseline = free_pages(guest.command("mem"))
        qmp = Monitor(root / "qmp.sock")
        send(guest, "/data/minikwm browser --trace" + (" --desktop-profile" if args.profile else ""))
        if args.reject_no_profile:
            output=guest.until("web-fonts build requires --desktop-profile",timeout=90)
            output+=guest.until("minik> ",timeout=90)
            final=free_pages(guest.command("mem"))
            assert final==baseline,(baseline,final)
            result.update(rejected=output,baseline_free_pages=baseline,final_free_pages=final)
            (root/"evidence.json").write_text(json.dumps(result,indent=2)+"\n")
            guest.halt()
            print(f"PASS native rich profile guard: {root}",flush=True)
            return
        result["ready"] = guest.until("browser: ready", timeout=90)
        captures = {}
        paths=["/400","/700","/750","/800","/unused","/spaces","/fallback","/generic","/bad","/malformed","/weight-fallback","/no-referrer","/meta-no-referrer","/again"]
        if args.dictionary_mode!="valid":
            paths=["/400","/generic","/again"]
        if args.apple: paths.append("/apple")
        if args.fit_only: paths=["/apple"]
        if args.live_url: paths=[]
        widths={}
        ink={}
        def address_url(target):
            key(qmp, "ctrl", "l")
            guest.until("edit=true status=ENTER", timeout=90)
            guest.until("minikwm: repaint complete", timeout=90)
            for character in target:
                text(qmp, character)
                guest.until("minikwm: repaint complete", timeout=90)
            key(qmp, "ret")
        def address(path):
            address_url(f"http://10.0.2.2:{server.server_address[1]}{path}")
        for path in paths:
            request_start = len(server.requests)
            address(path)
            output = guest.until("edit=false status=PAGE", timeout=120)
            output += guest.until("\n", timeout=30)
            guest.until("minikwm: repaint complete", timeout=90)
            image = screenshot(qmp, root / f"{path[1:]}.ppm")
            result[path] = output
            # Exclude chrome/status: only native page pixels.
            width, height, pixels = image
            captures[path] = page_pixels(image)
            assert "PAGE LOADED" in output, output
            if args.profile and args.dictionary_mode=="valid" and path in ("/unused", "/spaces"):
                assert "FONTS OK 1 FAIL 0" in output, output
                requests = server.requests[request_start:]
                assert "/fonts/font.woff2" in requests, requests
                assert "/missing.woff2" not in requests, requests
            if args.profile and args.dictionary_mode=="valid" and path in ("/400", "/700", "/750", "/800", "/again", "/no-referrer", "/meta-no-referrer", "/weight-fallback"):
                assert ("FONTS OK 1 FAIL 1" if path=="/weight-fallback" else "FONTS OK 1 FAIL 0") in output, output
                assert "decoded=" in output and "arena_peak=" in output, output
                rectangles=re.findall(r"font text family=.*?weight=(\d+) size64=(\d+) rect=(-?\d+),(-?\d+),(\d+),(\d+)",output)
                assert rectangles and int(rectangles[-1][1])==40*64+8,output
                widths[path]=int(rectangles[-1][4])
                _,_,rx,ry,rw,rh=map(int,rectangles[-1])
                background_at=((172+ry+rh-1)*width+112+rx+rw-1)*3
                background=pixels[background_at:background_at+3]
                ink[path]=sum(pixels[((172+ry+y)*width+112+rx+x)*3:((172+ry+y)*width+112+rx+x)*3+3]!=background
                    for y in range(rh) for x in range(min(8,rw)))
                assert ink[path]>20,"native proportional first glyph is missing"
                if path in ("/no-referrer","/meta-no-referrer"):
                    requests=[head for target,head in server.headers if target=="/fonts/font.woff2"]
                    assert requests and not any(line.lower().startswith("referer:") for line in requests[-1].splitlines()),requests[-1]
            if path == "/fallback":
                assert "FONTS OK 0 FAIL 0" in output, output
            if path=="/generic":
                assert "FONTS OK 0 FAIL 0" in output and "generic sans fallback=bundled Inter atlas" in output,output
                assert captures[path]!=captures.get("/fallback"),"generic fallback retained bitmap monospace pixels"
            if args.dictionary_mode!="valid" and path in ("/400","/again"):
                assert "FONTS OK 0 FAIL 1" in output and ("Brotli decoder resource" in output or "Brotli decoder dictionary" in output),output
            if path == "/bad":
                assert "FONTS OK 0 FAIL 1" in output and "404" in output, output
            if path == "/malformed":
                assert "FONTS OK 0 FAIL 1" in output and "malformed font" in output,output
            if path == "/apple":
                assert "STYLES OK 0 FAIL 1" in output and "CSS ERROR" in output and "FONTS OK 0 FAIL 0" in output,output
                assert "HTTP status rejected" in output and ("403" in output or "404" in output),output
            if path == "/again":
                address("/oversized-page")
                rejected=guest.until("edit=true status=ERROR (PAGE UNCHANGED):",timeout=90)
                rejected+=guest.until("\n",timeout=30)
                guest.until("minikwm: repaint complete",timeout=90)
                unchanged=screenshot(qmp,root/"rejected-navigation.ppm")
                assert page_pixels(unchanged)==captures[path],"rejected navigation discarded old font pixels"
                assert "HTTP size or receive budget exceeded" in rejected,rejected
                result["rejected_navigation"]=rejected
        if args.live_url:
            address_url(args.live_url)
            output=guest.until("edit=false status=PAGE",timeout=300)
            output+=guest.until("\n",timeout=30)
            guest.until("minikwm: repaint complete",timeout=180)
            screenshot(qmp,root/"live.ppm")
            result.update(live_url=args.live_url,live_output=output)
            assert "browser: state HTTP=200" in output,output
            if args.live_url=="https://www.apple.com/":
                assert "font loaded family=SF Pro Display weight=600-600" in output,output
                assert "font loaded family=SF Pro Text" in output,output
        if args.profile and args.dictionary_mode=="valid" and not args.live_url:
            assert captures["/400"] != captures["/700"], "variable weight did not change native glyphs"
            assert captures["/400"] != captures["/fallback"], "font did not replace native bitmap pixels"
            assert captures["/400"] == captures["/again"], "navigation/reset changed matching glyphs"
            assert captures["/750"] != captures["/800"], "750/800 variable axes did not change native glyphs"
            assert widths["/400"]<widths["/700"],widths
            assert widths["/400"]==widths["/again"],widths
            assert widths["/400"]==widths["/weight-fallback"],widths
            assert captures["/400"]==captures["/weight-fallback"],"failed best descriptor prevented genuine available-face fallback"
            assert captures["/400"]==captures["/no-referrer"]==captures["/meta-no-referrer"],"no-referrer policy changed glyphs"
        key(qmp, "f10")
        guest.until("minik> ", timeout=90)
        final = free_pages(guest.command("mem"))
        assert final == baseline, (baseline, final)
        samples = [int(value) for value in re.findall(rb"owned=(\d+) name=minikwm ", guest.transcript)]
        assert samples and max(samples) <= (2048 if args.profile else 512), samples
        result.update(requests=server.requests,request_headers=server.headers, owned_samples=samples, text_widths=widths,first_glyph_ink=ink,baseline_free_pages=baseline,
            final_free_pages=final,variable_pixels=args.profile and args.dictionary_mode=="valid" and not args.live_url,reset_pixels=args.profile and args.dictionary_mode=="valid" and not args.live_url)
        (root / "evidence.json").write_text(json.dumps(result, indent=2) + "\n")
        guest.halt()
        print(f"PASS native fonts: {root}", flush=True)
    finally:
        if qmp:
            qmp.close()
        (root / "serial.log").write_bytes(guest.transcript)
        guest.close()
        server.shutdown()
        server.server_close()
        thread.join(timeout=5)

if __name__ == "__main__":
    main()
