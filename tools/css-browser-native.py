#!/usr/bin/env python3
"""Frozen public bytes through the actual shipping browser; no host-rendered output."""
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
import time

from commands import response
from smoke import Minik, ROOT, free_pages
from minikwm import Monitor, provision, upgrade, screenshot, send, pixel, mouse, move

helpers = runpy.run_path(str(ROOT / "tools/graphical-browser.py"))
key, text = helpers["key"], helpers["text"]
latin = runpy.run_path(str(ROOT / "tools/generate-latin-font.py"))["CHARACTERS"]

def find_latin(image, scale, word="Guía", color=(26,43,60)):
    width, height, pixels = image
    mono = (ROOT / "apps/assets/mono-gray.bin").read_bytes()
    supplement = (ROOT / "apps/assets/latin-gray.bin").read_bytes()
    size=16*scale
    cell_width,cell_height=(size*3+4)//5,size+(size+3)//4
    cells=cell_width*cell_height
    font_offset=16150 if scale==1 else 77900
    latin_offset=len(latin)*(5*10+8*15+(10*20+15*30 if scale==2 else 0))
    points = []
    for index, character in enumerate(word):
        if character.isascii():
            data, offset = mono, font_offset + (ord(character)-32)*cells
        else:
            data = supplement
            offset = latin_offset + latin.index(character)*cells
        for y in range(cell_height):
            for x in range(cell_width):
                at = offset+y*cell_width+x
                value = (data[at//2] >> 4 if at%2==0 else data[at//2]&15)
                if value == 15:
                    points.append((index*cell_width+x,y))
    for y in range(172*scale,min(height-20*scale,600*scale)):
        for x in range(112*scale,min(width-len(word)*cell_width,1160*scale)):
            if all(pixel(image,x+dx,y+dy)==color for dx,dy in points):
                return [x,y]
    raise AssertionError(f"native {word} glyphs not found")

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso",type=Path,required=True)
    parser.add_argument("--binary",type=Path,required=True)
    parser.add_argument("--decoder-data",type=Path,help="Generated Brotli dictionary installed only on the private proof disk")
    parser.add_argument("--fallback-fonts",type=Path,help="Directory containing the four licensed browser fallback faces")
    parser.add_argument("--snapshot",type=Path,required=True)
    parser.add_argument("--evidence",type=Path,required=True)
    parser.add_argument("--cpus",type=int,choices=(2,4),required=True)
    parser.add_argument("--scale",type=int,choices=(1,2),default=1)
    parser.add_argument("--profile",action="store_true")
    parser.add_argument("--https-smoke",action="store_true",help="Unmodified public HTTPS transport; 403 is not bypassed")
    parser.add_argument("--live-url",help="Capture an unchanged HTTPS page; preserve render errors without claiming completeness")
    parser.add_argument("--live-urls",type=Path,help="JSON site manifest; capture up to 20 real HTTPS pages in one private guest")
    parser.add_argument("--phase",choices=("before","after"),required=True)
    parser.add_argument("--flex",action="store_true")
    parser.add_argument("--resource-proof",action="store_true",help="Focused stylesheet limits, horizontal pixels/hits/history and exact exit reclamation")
    parser.add_argument("--scroll-proof",action="store_true",help="Capture and verify two real PageDown views and return to the top of one live HTTPS page")
    parser.add_argument("--corpus-scroll-proof",action="store_true",help="Verify bounded PageDown offsets/pixels and return to top for loaded corpus pages; record errors and documents fitting the viewport")
    parser.add_argument("--grid-patterns",action="store_true",help="Verify actual repeated Grid pixels, link hitbox and invalid-pattern recovery")
    parser.add_argument("--flex-baseline",action="store_true",help="Capture last-good pre-flex ELF without asserting new geometry")
    args = parser.parse_args()
    live_sites = []
    if args.live_url and args.live_urls:
        parser.error("choose --live-url or --live-urls")
    if args.live_urls:
        live_sites = json.loads(args.live_urls.read_text())
        if not isinstance(live_sites,list) or not 1 <= len(live_sites) <= 20:
            parser.error("--live-urls requires 1 to 20 sites")
        seen = set()
        for site in live_sites:
            if (not isinstance(site,dict) or not re.fullmatch(r"[a-z][a-z0-9-]{0,63}",site.get("id",""))
                or not isinstance(site.get("url"),str) or not site["url"].startswith("https://")
                or site["id"] in seen):
                parser.error("invalid or duplicate HTTPS site")
            seen.add(site["id"])
    elif args.live_url:
        live_sites = [{"id":"live-web","url":args.live_url}]
    if args.live_url and not args.live_url.startswith("https://"):
        parser.error("--live-url requires HTTPS")
    if args.scale==2 and not args.profile:
        parser.error("native scale2 requires the existing --desktop-profile")
    if args.grid_patterns and args.phase!="after":
        parser.error("--grid-patterns requires --phase after")
    if args.resource_proof and (args.phase!="after" or live_sites):
        parser.error("--resource-proof requires --phase after without live URLs")
    if args.scroll_proof and (args.phase!="after" or len(live_sites)!=1):
        parser.error("--scroll-proof requires --phase after and exactly one live HTTPS page")
    if args.corpus_scroll_proof and (args.phase!="after" or not live_sites or args.scroll_proof):
        parser.error("--corpus-scroll-proof requires --phase after with live URLs and without --scroll-proof")
    launch_command="/data/minikwm browser --trace"+(" --desktop-profile" if args.profile else "")+(" --scale 2" if args.scale==2 else "")
    if args.scale==2:
        original=subprocess.Popen
        def hidpi(command,**kwargs):
            if command[0]=="qemu-system-x86_64":
                command=command[:1]+["-vga","std","-global","VGA.vgamem_mb=32",
                    "-global","VGA.xres=2560","-global","VGA.yres=1600"]+command[1:]
            return original(command,**kwargs)
        subprocess.Popen=hidpi
    args.evidence.mkdir(parents=True,exist_ok=True)
    root=Path(tempfile.mkdtemp(prefix=f"css-{args.phase}-{args.cpus}-{args.scale}-",dir=args.evidence)).resolve()
    html=(args.snapshot/"page.html").read_bytes()
    css=(args.snapshot/"site.css").read_bytes()
    fixture=("<p id='out' class='box' style='font-size:16px;font-family:monospace'>Guía Diagnóstico</p>"
             "<style>#out{color:red}</style><link rel='STYLESHEET' href='../styles/start.css'>"
             "<style>#out{color:#1a2b3c}</style>").encode()
    class Handler(socketserver.BaseRequestHandler):
        def handle(self):
            self.request.settimeout(20); request=bytearray()
            while b"\r\n\r\n" not in request:
                data=self.request.recv(1024)
                if not data: return
                request.extend(data); assert len(request)<=4096
            target=bytes(request).split(b" ",2)[1].decode()
            self.server.requests.append(target)
            if target=="/": result=response(html,extra=b"Content-Type: text/html; charset=utf-8\r\n")
            elif target=="/web/assets/site-BOSYSq0Q.css": result=response(css,extra=b"Content-Type: text/css; charset=utf-8\r\n")
            elif target=="/start": result=response(b"",b"302 Found",b"Location: /pages/fixture.html\r\n")
            elif target=="/pages/fixture.html": result=response(fixture,extra=b"Content-Type: text/html; charset=utf-8\r\n")
            elif target=="/styles/start.css": result=response(b"",b"302 Found",b"Location: /css/main.css\r\n")
            elif target=="/css/main.css": result=response(b":root{--ink:blue}.box{padding:14px;background:#eaf2ff;color:var(--ink)}",extra=b"Content-Type: text/css\r\n")
            elif target=="/inline-bad.html": result=response(b"<style>p{</style><p id='out' style='font-size:16px;font-family:monospace'>Before</p><script>document.getElementById('out').textContent='Preserved';</script>",extra=b"Content-Type: text/html\r\n")
            elif target=="/limit.html": result=response(b"<p>Preserved</p>"+b"<link rel='stylesheet' href='/small.css'>"*(17 if args.profile else 9),extra=b"Content-Type: text/html\r\n")
            elif target=="/basic-large.html": result=response(b"<p>Large page</p><!--"+b"x"*(97*1024)+b"-->",extra=b"Content-Type: text/html\r\n")
            elif target=="/large-css.html":
                result=response(b"<p style='font-size:16px;font-family:monospace'>Gu\xc3\xada</p><link rel='stylesheet' href='/large.css'>",
                                extra=b"Content-Type: text/html\r\n")
            elif target=="/large.css":
                result=response(b"/*"+b"x"*(350*1024)+b"*/p{color:#1a2b3c;background:#eaf2ff;padding:14px}",
                                extra=b"Content-Type: text/css\r\n")
            elif target=="/legacy.html":
                result=response(b"<META HTTP-EQUIV='content-type' CONTENT='text/html; charset=iso-8859-1'>"
                    b"<p style='font-size:16px;font-family:monospace;color:#1a2b3c'>Gu\xeda</p>",
                    extra=b"Content-Type: text/html\r\n")
            elif target=="/gif-first-frame.html":
                result=response(b"<img src='/red.gif' style='width:32px;height:32px'>",
                                extra=b"Content-Type: text/html\r\n")
            elif target=="/red.gif":
                result=response(b"GIF89a\x01\x00\x01\x00\x80\x00\x00\xff\x00\x00\x00\x00\x00\x2c\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02\x44\x01\x00\x3b",
                                extra=b"Content-Type: image/gif\r\n")
            elif target=="/gif-resize.html":
                result=response(b"<img id='picture' src='/red.gif' style='width:32px;height:32px'>"
                    b"<button style='display:block;width:64px;height:24px' "
                    b"onclick=\"document.getElementById('picture').style.width='1024px';"
                    b"document.getElementById('picture').style.height='1024px'\">Resize</button>",
                    extra=b"Content-Type: text/html\r\n")
            elif target=="/oversized-css.html":
                result=response(b"<p>Preserved</p><link rel='stylesheet' href='/oversized.css'>",
                                extra=b"Content-Type: text/html\r\n")
            elif target=="/oversized.css":
                result=response(b"/*"+b"x"*(1024*1024)+b"*/p{color:red}",
                                extra=b"Content-Type: text/css\r\n")
            elif target=="/horizontal.html":
                result=response(b"<html style='overflow-y:scroll'><body><a href='/start' style='display:block;position:relative;left:1200px;width:20px;height:20px;background:#ff0077'>F</a></body></html>",
                                extra=b"Content-Type: text/html\r\n")
            elif target=="/padding-final-font.html":
                result=response(b"<html style='font-size:16px'><body>"
                    b"<div style='padding-left:calc(2rem - 1em);font-size:48px'><div style='width:20px;height:20px;background:red'></div></div>"
                    b"<div style='font-size:48px;padding-left:calc(2rem - 1em)'><div style='width:20px;height:20px;background:#00ff00'></div></div>"
                    b"<div style='padding-left:calc(1em - 2rem);font-size:48px'><div style='width:20px;height:20px;background:blue'></div></div>"
                    b"<div style='padding-left:6px;padding-left:-0px'><div style='width:20px;height:20px;background:#ffff00'></div></div>"
                    b"<div style='padding-left:6px;padding-left:-0em'><div style='width:20px;height:20px;background:#00ffff'></div></div>"
                    b"<div style='padding-left:6px;padding-left:-0'><div style='width:20px;height:20px;background:#ff00ff'></div></div>"
                    b"</body></html>", extra=b"Content-Type: text/html\r\n")
            elif target=="/many-links.html": result=response(b"<a href='/start'>A</a>"*64+b"<a href='/last'>Last</a>",extra=b"Content-Type: text/html\r\n")
            elif target=="/last": result=response(b"<p>65th link reached</p>",extra=b"Content-Type: text/html\r\n")
            elif target=="/responsive-attrs.html": result=response(b"<style>@media(max-height:600px){[data-test=x]{width:81px;height:23px;background:#112233}}</style><div data-test=x></div>",extra=b"Content-Type: text/html\r\n")
            elif target=="/rounded-alpha.html": result=response(b"<div style='width:40px;height:40px;background:blue'><div style='width:40px;height:40px;background:rgba(255,0,0,.5);border:6px solid #00ff00;border-radius:10px'></div></div><img src='/rounded-red.png' style='width:32px;height:32px;border-radius:8px'>",extra=b"Content-Type: text/html\r\n")
            elif target=="/rounded-red.png": result=response((ROOT/"apps/image/fixtures/red.png").read_bytes(),extra=b"Content-Type: image/png\r\n")
            elif target=="/image-priority.html": result=response(b"<img src='/rounded-red.png' style='width:8px;height:8px'>"*16+b"<div><img src='/rounded-red.png' style='width:64px;height:64px'></div>",extra=b"Content-Type: text/html\r\n")
            elif target=="/svg-cache.html":
                positions="".join(
                    f".icon-{i}{{position:absolute;left:{i%12*8}px;top:{i//12*8}px;width:8px;height:8px}}"
                    for i in range(24))
                icons="".join(
                    f"<svg class='icon-{i}' width='8' height='8' viewBox='0 0 8 8'>"
                    "<path fill='#00ff00' d='M0 0 L8 0 L8 8 L0 8 Z'/></svg>"
                    for i in range(24))
                result=response(("<style>"+positions+"</style><div style='position:relative;width:100px;height:24px'>"+icons+
                                 "</div><img src='/rounded-red.png' style='width:64px;height:64px'>").encode(),
                                extra=b"Content-Type: text/html\r\n")
            elif target=="/small.css": result=response(b"p{color:blue}",extra=b"Content-Type: text/css\r\n")
            elif target=="/flex.html": result=response((ROOT/"tools/fixtures/flex.html").read_bytes(),extra=b"Content-Type: text/html; charset=utf-8\r\n")
            elif target=="/grid-patterns.html": result=response((ROOT/"tools/fixtures/grid-repeated-pattern.html").read_bytes(),extra=b"Content-Type: text/html; charset=utf-8\r\n")
            elif target=="/grid-invalid.html":
                result=response(b"<style>div{display:grid;grid-template-columns:repeat(3,20px minmax(0px,1fr) 10px)}</style><div><p>Preserved</p></div>",
                                extra=b"Content-Type: text/html\r\n")
            elif target=="/f":
                self.server.grid_selected.set()
                result=response(b"<p>Selected repeated Grid link</p>",extra=b"Content-Type: text/html\r\n")
            elif target=="/selected.html": result=response(b"<p>Selected flex link</p>",extra=b"Content-Type: text/html\r\n")
            elif target=="/nested-flex.html":
                result=response(b"<div style='display:flex'>"*18+b"<span>content</span>"+b"</div>"*18,
                                extra=b"Content-Type: text/html\r\n")
            elif target in ("/mime.html","/bad.html","/slow.html"):
                name=target.removesuffix(".html")
                result=response(f"<p>Preserved</p><link rel='stylesheet' href='{name}.css'>".encode(),
                                extra=b"Content-Type: text/html\r\n")
            elif target=="/mime.css": result=response(b"p{color:red}",extra=b"Content-Type: text/html\r\n")
            elif target=="/bad.css": result=response(b"p{color:red}",b"404 Not Found",b"Content-Type: text/css\r\n")
            elif target=="/slow.css":
                self.server.slow.set()
                time.sleep(2); result=response(b"p{color:blue}",extra=b"Content-Type: text/css\r\n")
            else: result=response(b"Missing",b"404 Not Found")
            try: self.request.sendall(result)
            except (BrokenPipeError,ConnectionResetError): pass
    server=socketserver.ThreadingTCPServer(("127.0.0.1",0),Handler)
    server.daemon_threads=True;server.requests=[]
    server.slow=threading.Event()
    server.grid_selected=threading.Event()
    thread=threading.Thread(target=server.serve_forever,daemon=True);thread.start()
    blank,disk=root/"blank.img",root/"browser.img"; provision(blank)
    guest=Minik(iso=args.iso,disk=blank,network=False,cpus=args.cpus)
    try: guest.until("minik> ",timeout=90);guest.halt()
    finally: guest.close()
    binary=root/"minikwm.elf"
    subprocess.run(["x86_64-linux-gnu-objcopy","--strip-all",args.binary,binary],check=True)
    additions=[f"/data/minikwm={binary}",
        f"/data/mono-large.bin={ROOT/'apps/assets/mono-large.bin'}",
        f"/data/inter-gray-32.bin={ROOT/'apps/assets/inter-gray-32.bin'}"]
    if args.decoder_data:
        additions.append(f"/data/brotli-dictionary.bin={args.decoder_data.resolve()}")
    if args.fallback_fonts:
        for name in ("browser-sans.ttf","browser-sans-bold.ttf","browser-serif.ttf","browser-serif-bold.ttf"):
            source = args.fallback_fonts / name
            if not source.is_file():
                parser.error(f"missing fallback font: {source}")
            additions.append(f"/data/{name}={source.resolve()}")
    upgrade(blank,disk,additions=additions)
    guest=Minik(iso=args.iso,disk=disk,cpus=args.cpus,qmp=root/"qmp.sock",
                capture=str(root.relative_to(ROOT/"build")/"network.pcap"))
    qmp=None
    try:
        guest.until("minik> ",timeout=90);baseline=free_pages(guest.command("mem"))
        qmp=Monitor(root/"qmp.sock")
        send(guest,launch_command)
        ready=guest.until("browser: ready",timeout=90)
        assert f"minikwm: scale={args.scale} logical=1280x800" in ready,ready
        def address(path):
            key(qmp,"ctrl","l")
            guest.until("edit=true status=ENTER",timeout=90)
            guest.until("minikwm: repaint complete",timeout=90)
            target=path if path.startswith("https://") else f"http://10.0.2.2:{server.server_address[1]}{path}"
            for character in target:
                text(qmp,character)
                guest.until("minikwm: repaint complete",timeout=90)
            key(qmp,"ret")
        def load(path,label):
            address(path)
            output=guest.until("status=" if path.startswith("https://") else "edit=false status=PAGE",timeout=300 if live_sites else 120)
            output+=guest.until("\n",timeout=30)
            output+=guest.until("minikwm: repaint complete",timeout=90)
            image=screenshot(qmp,root/f"{label}.ppm")
            assert image[:2]==((1280,800) if args.scale==1 else (2560,1600))
            return output,image
        if live_sites:
            captures = []
            digest = hashlib.sha256(binary.read_bytes()).hexdigest()
            for site in live_sites:
                target = root if args.live_url else root / site["id"]
                target.mkdir(exist_ok=True)
                output,image=load(site["url"],str((target/"live-web").relative_to(root)))
                move(qmp,-image[0],-image[1])
                top_image=screenshot(qmp,target/"live-web.ppm")
                result={
                "requested_url":site["url"],
                "renderer":"native Minik own engine; no host browser or rewritten response",
                "status":output,"cpus":args.cpus,"profile":args.profile,"scale":args.scale,
                "width":image[0],"height":image[1],
                "binary_sha256":digest,
                "screenshot":"live-web.png","native_stack_bytes":65536,
                "baseline_free_pages":baseline,
                "page_retained":"PAGE UNCHANGED" in output,
                "cursor_moved_outside_page":True,
                }
                if args.decoder_data:
                    result["decoder_data_sha256"]=hashlib.sha256(args.decoder_data.read_bytes()).hexdigest()
                if args.corpus_scroll_proof and "status=PAGE LOADED" not in output:
                    result["scroll_proof_skipped"]="Requested page did not render completely"
                if args.scroll_proof or args.corpus_scroll_proof and "status=PAGE LOADED" in output:
                    positions=[]
                    previous_image=top_image
                    previous_offset=0
                    for step in range(1,3):
                        key(qmp,"pgdn")
                        state=guest.until("browser: state HTTP=",timeout=120)
                        state+=guest.until("\n",timeout=30)
                        state+=guest.until("minikwm: repaint complete",timeout=90)
                        position=re.search(r"\bscroll=(\d+)\b",state)
                        assert position,state
                        if args.scroll_proof:
                            assert int(position[1])>previous_offset,state
                        else:
                            extent=re.search(r"\bdocument=(\d+) viewport=(\d+)\b",state)
                            assert extent,state
                            maximum=max(0,int(extent[1])-int(extent[2]))
                            assert min(previous_offset,maximum)<=int(position[1])<=maximum,state
                            assert int(position[1])>previous_offset or int(position[1])==maximum,state
                        positions.append(int(position[1]))
                        scrolled=screenshot(qmp,target/f"live-web-scrolled-{step}.ppm")
                        changed=sum(pixel(top_image,x,y)!=pixel(scrolled,x,y)
                            for y in range(172*args.scale,618*args.scale)
                            for x in range(112*args.scale,1168*args.scale))
                        if args.scroll_proof or positions[-1]>0:
                            assert changed>0,"PageDown did not change actual page pixels"
                        if args.corpus_scroll_proof:
                            moved=sum(pixel(previous_image,x,y)!=pixel(scrolled,x,y)
                                for y in range(172*args.scale,618*args.scale)
                                for x in range(112*args.scale,1168*args.scale))
                            assert positions[-1]==previous_offset or moved>0,"Increasing scroll did not change actual page pixels"
                        previous_image=scrolled
                        previous_offset=positions[-1]
                        result[f"scroll_{step}"]={"offset":positions[-1],
                            "changed_page_pixels":changed,"status":state,
                            "screenshot":f"live-web-scrolled-{step}.png"}
                    for _ in positions:
                        key(qmp,"pgup")
                        state=guest.until("browser: state HTTP=",timeout=120)
                        state+=guest.until("\n",timeout=30)
                        guest.until("minikwm: repaint complete",timeout=90)
                    assert re.search(r"\bscroll=0\b",state),state
                    screenshot(qmp,target/"live-web-returned-top.ppm")
                    result["vertical_scroll_returned_to_top"]=True
                    if args.corpus_scroll_proof:
                        result["scrollable_document"]=any(positions)
                (target/"preview.json").write_text(json.dumps(result,indent=2)+"\n")
                captures.append((target,result))
                print(f"CAPTURE native {site['id']}: {target}",flush=True)
            key(qmp,"f10");guest.until("minik> ",timeout=90)
            final=free_pages(guest.command("mem"))
            for target,result in captures:
                result["final_free_pages"]=final
                (target/"preview.json").write_text(json.dumps(result,indent=2)+"\n")
            if args.live_urls:
                (root/"battery.json").write_text(json.dumps({
                    "sites":live_sites,"binary_sha256":digest,"scale":args.scale,
                    "baseline_free_pages":baseline,"final_free_pages":final,
                    "captures":[str(target.relative_to(root)) for target,_ in captures],
                },indent=2)+"\n")
            assert final==baseline,(baseline,final)
            guest.halt()
            print(f"CAPTURE native web (render diagnostics retained): {root}",flush=True)
            return
        if args.https_smoke:
            status,_=load("https://www.engineergame.com/","public-https")
            assert re.search(r"browser: state HTTP=(200|403) ",status),status
            https_status=status.rsplit("browser: state",1)[-1]
        output,real=load("/","01-frozen-real-page")
        assert "200" in output,output
        if args.phase=="before" or not args.profile: assert "DOM node budget exceeded" in output,output
        else: assert "DOM node budget exceeded" not in output,output
        if args.profile:
            assert "status=PAGE LOADED" in output,output
            assert "layout operation budget exceeded" not in output,output
            assert "layout measurement budget exceeded" not in output,output
            assert "layout extent budget exceeded" not in output,output
        if args.phase=="after": assert "/web/assets/site-BOSYSq0Q.css" in server.requests,server.requests
        else: assert server.requests==["/"],server.requests
        result={"phase":args.phase,"cpus":args.cpus,"scale":args.scale,"profile":args.profile,
                "html_sha256":hashlib.sha256(html).hexdigest(),"css_sha256":hashlib.sha256(css).hexdigest(),
                "binary_sha256":hashlib.sha256(binary.read_bytes()).hexdigest(),"real_status":output}
        if args.https_smoke:
            result["public_https_status"]=https_status
        output,image=load("/start","02-order-redirect-utf8")
        assert "PAGE LOADED" in output,output
        if args.phase=="after":
            assert server.requests[-4:]==["/start","/pages/fixture.html","/styles/start.css","/css/main.css"]
            result["latin_native_pixels"]=find_latin(image,args.scale)
            assert sum(pixel(image,x,y)==(234,242,255) for x in range(112*args.scale,400*args.scale)
                       for y in range(172*args.scale,270*args.scale))>500*args.scale
            for path in ("/mime.html","/bad.html"):
                status,_=load(path,path[1:-5]); assert "CSS ERROR" in status,status
            status,image=load("/large-css.html","streamed-large-css")
            if args.profile:
                assert "PAGE LOADED" in status and "STYLES OK 1 FAIL 0" in status,status
                result["large_stylesheet_actual_native_pixels"]=find_latin(image,args.scale)
            else:
                assert "CSS ERROR: HTTP size or receive budget exceeded" in status,status
            status,_=load("/oversized-css.html","streamed-css-budget")
            assert "CSS ERROR: HTTP size or receive budget exceeded" in status,status
            result["streamed_stylesheet_budget_remains_bounded"]=True
            if args.resource_proof:
                status,image=load("/padding-final-font.html","padding-final-font")
                assert "PAGE LOADED" in status,status
                for x,y,color in [(116,176,(255,0,0)),(116,196,(0,255,0)),(132,216,(0,0,255)),
                                  (116,236,(255,255,0)),(116,256,(0,255,255)),(116,276,(255,0,255))]:
                    assert pixel(image,x*args.scale,y*args.scale)==color,(x,y,pixel(image,x*args.scale,y*args.scale),color)
                result["physical_padding_final_font_actual_native_pixels"]=True
                status,image=load("/legacy.html","declared-legacy-encoding")
                assert "document decoded=windows-1252" in status and "PAGE LOADED" in status,status
                result["declared_legacy_encoding_native_pixels"]=find_latin(image,args.scale)
                status,image=load("/gif-first-frame.html","gif-first-frame-native")
                assert "PAGE LOADED" in status and "images decoded=1 failed=0" in status,status
                assert pixel(image,116*args.scale,176*args.scale)==(255,0,0),pixel(image,116*args.scale,176*args.scale)
                result["gif_first_frame_actual_native_pixels"]=True
                status,image=load("/gif-resize.html","gif-before-resize")
                assert "PAGE LOADED" in status and pixel(image,116*args.scale,176*args.scale)==(255,0,0),status
                move(qmp,-image[0],-image[1]);move(qmp,120*args.scale,214*args.scale)
                mouse(qmp,button=True);mouse(qmp,button=False)
                if args.profile:
                    guest.until("browser: image request node",timeout=90)
                else:
                    guest.until("browser: images decoded=2 failed=0",timeout=90)
                guest.until("minikwm: repaint complete",timeout=90)
                resized=screenshot(qmp,root/"gif-retained-after-resize.ppm")
                assert pixel(resized,116*args.scale,176*args.scale)==(255,0,0),pixel(resized,116*args.scale,176*args.scale)
                result["failed_resize_preserved_actual_native_raster" if args.profile
                       else "adaptive_resize_actual_native_pixels"]=True
            status,image=load("/horizontal.html","horizontal-before")
            assert "PAGE LOADED" in status and "unsupported nested scrolling" not in status,status
            for _ in range(10):
                key(qmp,"right")
                guest.until("minikwm: repaint complete",timeout=90)
            image=screenshot(qmp,root/"horizontal-after.ppm")
            assert pixel(image,1166*args.scale,190*args.scale)==(255,0,119),pixel(image,1166*args.scale,190*args.scale)
            move(qmp,-image[0],-image[1]);move(qmp,1154*args.scale,180*args.scale)
            mouse(qmp,button=True);mouse(qmp,button=False)
            guest.until("edit=false status=PAGE LOADED",timeout=90)
            guest.until("minikwm: repaint complete",timeout=90)
            assert server.requests[-4:]==["/start","/pages/fixture.html","/styles/start.css","/css/main.css"],server.requests[-4:]
            key(qmp,"b");guest.until("edit=false status=PAGE LOADED",timeout=90)
            guest.until("minikwm: repaint complete",timeout=90)
            restored=screenshot(qmp,root/"horizontal-history.ppm")
            assert pixel(restored,1166*args.scale,190*args.scale)==(255,0,119)
            key(qmp,"b");guest.until("edit=false status=PAGE LOADED",timeout=90)
            guest.until("minikwm: repaint complete",timeout=90)
            result["horizontal_viewport_actual_native_pixels_and_hit"]=True
            if args.resource_proof:
                key(qmp,"f10");guest.until("minik> ",timeout=90)
                final=free_pages(guest.command("mem"))
                assert final==baseline,(baseline,final)
                result.update(baseline_free_pages=baseline,final_free_pages=final,
                    native_stack_bytes=65536,requests=server.requests)
                (root/"evidence.json").write_text(json.dumps(result,indent=2)+"\n")
                guest.halt();print(f"PASS native resource/horizontal proof: {root}",flush=True)
                return
            status,image=load("/inline-bad.html","inline-error-preserved-dom")
            assert "PAGE LOADED" in status and "CSS ERROR: malformed stylesheet" in status,status
            result["css_error_preserved_js_pixels"]=find_latin(image,args.scale,"Preserved",(21,52,72))
            start=len(server.requests)
            status,_=load("/limit.html","request-budget")
            request_limit=16 if args.profile else 8
            assert f"CSS ERROR: stylesheet request limit {request_limit}" in status,status
            assert server.requests[start:].count("/small.css")==request_limit,server.requests[start:]
            if args.profile:
                status,_=load("/basic-large.html","profile-large-response")
                assert "PAGE LOADED" in status,status
            else:
                address("/basic-large.html")
                status=guest.until("edit=true status=ERROR (PAGE UNCHANGED):",timeout=90)
                status+=guest.until("\n",timeout=30)
                guest.until("minikwm: repaint complete",timeout=90)
                assert "HTTP size or receive budget exceeded" in status,status
                result["bounded_response_preserves_previous_page"]=True
            status,_=load("/many-links.html","interactive-link-capacity")
            if args.profile:
                assert "links=65 " in status and "LINK LIMIT" not in status,status
                for selected in range(1,65):
                    key(qmp,"tab")
                    guest.until(f"selected={selected} ",timeout=90)
                    guest.until("minikwm: repaint complete",timeout=90)
                key(qmp,"ret")
                guest.until("edit=false status=PAGE LOADED",timeout=90)
                guest.until("minikwm: repaint complete",timeout=90)
                assert server.requests[-1]=="/last",server.requests[-1]
                result["interactive_65th_link_activated"]=True
                status,image=load("/responsive-attrs.html","responsive-attribute-selector")
                assert "PAGE LOADED" in status,status
                count=sum(pixel(image,x,y)==(17,34,51) for y in range(image[1]) for x in range(image[0]))
                assert count==81*23*args.scale*args.scale,count
                result["responsive_attribute_native_pixels"]=count
            else:
                assert "links=64 " in status and "LINK LIMIT: 64" in status,status
            status,image=load("/rounded-alpha.html","native-rounded-alpha")
            assert "PAGE LOADED" in status,status
            assert pixel(image,112*args.scale,172*args.scale)==(0,0,255)
            assert pixel(image,132*args.scale,173*args.scale)==(0,255,0)
            assert pixel(image,132*args.scale,192*args.scale)==(128,0,127)
            assert pixel(image,112*args.scale,212*args.scale)==(255,255,255)
            assert pixel(image,128*args.scale,228*args.scale)==(220,30,40)
            result["native_background_alpha_rounded_border_and_image"]=True
            status,image=load("/image-priority.html","native-visible-image-priority")
            assert "PAGE LOADED" in status and "VISIBLE IMAGES PRIORITIZED" not in status,status
            assert pixel(image,140*args.scale,212*args.scale)==(220,30,40)
            result["late_large_image_admitted_after_16_icons"]=True
            if not args.profile:
                address("/basic-large.html")
                status=guest.until("edit=true status=ERROR (PAGE UNCHANGED):",timeout=90)
                status+=guest.until("\n",timeout=30)
                guest.until("minikwm: repaint complete",timeout=90)
                assert "HTTP size or receive budget exceeded" in status,status
                image=screenshot(qmp,root/"image-preserved-after-failed-navigation.ppm")
                assert pixel(image,140*args.scale,212*args.scale)==(220,30,40)
                result["failed_navigation_preserves_cached_image"]=True
            status,image=load("/svg-cache.html","04-all-small-svg-images")
            assert "PAGE LOADED" in status and "VISIBLE IMAGES PRIORITIZED" not in status,status
            assert "browser: images decoded=25 failed=0" in status,status
            for i in range(24):
                assert pixel(image,(116+i%12*8)*args.scale,(176+i//12*8)*args.scale)==(0,255,0),(i,status)
            assert pixel(image,140*args.scale,240*args.scale)==(220,30,40)
            result["24_inline_svg_and_photo_visible"]=True
        if args.grid_patterns:
            status,image=load("/grid-patterns.html","grid-repeated-patterns")
            assert "PAGE LOADED" in status and "CSS ERROR" not in status,status
            geometry=json.loads((ROOT/"tools/fixtures/grid-repeated-pattern-geometry.json").read_text())["desktop"]
            boxes={name:rect for name,rect in geometry.items() if name!="grid"}
            expected=sum(rect[2]*rect[3] for rect in boxes.values())*args.scale*args.scale
            for name,(x,y,width,height) in boxes.items():
                for py in range((172+y)*args.scale,(172+y+height)*args.scale):
                    for px in range((112+x)*args.scale,(112+x+width)*args.scale):
                        assert pixel(image,px,py)==(255,0,0),(name,px,py,pixel(image,px,py))
            actual=sum(pixel(image,px,py)==(255,0,0)
                       for py in range(172*args.scale,204*args.scale)
                       for px in range(112*args.scale,254*args.scale))
            assert actual==expected,(actual,expected)
            result["grid_repeated_pattern_reference_rectangles_verified_by_pixels"]=boxes
            result["grid_repeated_pattern_native_red_pixels"]=actual
            move(qmp,-1280*args.scale,-800*args.scale)
            move(qmp,159*args.scale,194*args.scale)
            mouse(qmp,button=True);mouse(qmp,button=False)
            assert server.grid_selected.wait(30),"Actual repeated Grid link hitbox did not navigate"
            guest.until("links=0 ",timeout=90)
            guest.until("minikwm: repaint complete",timeout=90)
            screenshot(qmp,root/"grid-link-navigation.ppm")
            result["grid_repeated_pattern_mouse_navigation"]=True
            status,_=load("/grid-invalid.html","grid-invalid-pattern")
            assert "PAGE ERROR: unsupported grid sizing or placement" in status,status
            status,_=load("/grid-patterns.html","grid-pattern-recovery")
            assert "PAGE LOADED" in status and "CSS ERROR" not in status,status
            result["grid_invalid_pattern_error_and_recovery"]=True
        if args.flex or args.flex_baseline:
            status,image=load("/flex.html","04-flex-geometry")
            assert "PAGE LOADED" in status,status
            if not args.flex_baseline:
                green=[(x,y) for y in range(160*args.scale,400*args.scale)
                       for x in range(100*args.scale,600*args.scale) if pixel(image,x,y)==(0,255,0)]
                assert green,"Missing actual green flex item pixels"
                x0,y0=min(x for x,y in green),min(y for x,y in green)
                x1,y1=max(x for x,y in green)+1,max(y for x,y in green)+1
                assert (x1-x0,y1-y0)==(60*args.scale,30*args.scale),(x0,y0,x1,y1)
                origin=(x0//args.scale-115,y0//args.scale-45)
                assert origin==(112,172),origin
                geometry=json.loads((ROOT/"tools/fixtures/flex-geometry.json").read_text())
                for name,color in (("a",(255,0,0)),("b",(0,255,0)),("c",(0,0,255)),
                                   ("d",(255,0,0)),("e",(0,0,255))):
                    r=geometry[name]
                    for dx,dy in ((int(r["w"])-2,2),(int(r["w"])-2,int(r["h"])-2)):
                        point=((origin[0]+int(r["x"])+dx)*args.scale,
                               (origin[1]+int(r["y"])+dy)*args.scale)
                        assert pixel(image,*point)==color,(name,point,pixel(image,*point))
                result["flex_native_origin"]=origin
                result["flex_reference_sha256"]=hashlib.sha256((ROOT/"tools/fixtures/flex.html").read_bytes()).hexdigest()
                move(qmp,-1280*args.scale,-800*args.scale)
                move(qmp,(origin[0]+30)*args.scale,(origin[1]+60)*args.scale)
                mouse(qmp,button=True);mouse(qmp,button=False)
                deadline=time.monotonic()+30
                while "/selected.html" not in server.requests and time.monotonic()<deadline:
                    time.sleep(.05)
                assert "/selected.html" in server.requests,"Real flex link hitbox did not navigate"
                guest.until("edit=false status=PAGE",timeout=90)
                guest.until("minikwm: repaint complete",timeout=90)
                screenshot(qmp,root/"05-flex-link-navigation.ppm")
                result["flex_native_mouse_navigation"]=True
                status,_=load("/nested-flex.html","06-flex-work-budget")
                assert "layout operation budget exceeded" in status,status
                status,_=load("/flex.html","07-flex-after-work-error")
                assert "PAGE LOADED" in status and "layout operation budget" not in status,status
                result["flex_work_error_recovery"]=True
        key(qmp,"f10");guest.until("minik> ",timeout=90)
        assert free_pages(guest.command("mem"))==baseline
        if args.phase=="after":
            send(guest,launch_command+" &")
            started=guest.until("browser: ready",timeout=90)
            pid=int(re.search(r"display: acquired pid=(\d+)",started)[1])
            address("/slow.html")
            assert server.slow.wait(30),"CSS request never reached pending transport"
            killed=guest.command(f"kill {pid}",timeout=90)
            if "done 137" not in killed:
                guest.until("done 137",timeout=90)
                guest.until("minik> ",timeout=90)
            assert free_pages(guest.command("mem"))==baseline
            send(guest,launch_command)
            guest.until("browser: ready",timeout=90)
            _,image=load("/start","03-kill-recovery")
            result["recovered_latin_native_pixels"]=find_latin(image,args.scale)
            key(qmp,"f10");guest.until("minik> ",timeout=90)
            assert free_pages(guest.command("mem"))==baseline
            result["pending_css_kill_recovery"]=True
        samples=[int(n) for n in re.findall(rb"owned=(\d+) name=minikwm ",guest.transcript)]
        assert samples and max(samples)<=(2048 if args.profile else 512),samples
        result.update(requests=server.requests,owned_samples=samples,peak_sampled_owned=max(samples),
                      baseline_free_pages=baseline,final_free_pages=baseline,native_stack_bytes=65536)
        (root/"evidence.json").write_text(json.dumps(result,indent=2)+"\n")
        guest.halt();print(f"PASS native CSS: {root}",flush=True)
    except AssertionError:
        if qmp:
            screenshot(qmp,root/"capture-failed.ppm")
            (root/"cpu-failed.txt").write_text(qmp.hmp("info cpus"))
        raise
    finally:
        if qmp:qmp.close()
        (root/"serial.log").write_bytes(guest.transcript);guest.close()
        server.shutdown();server.server_close();thread.join(timeout=5)

if __name__=="__main__": main()
