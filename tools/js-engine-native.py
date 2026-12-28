#!/usr/bin/env python3
"""Own JS semantics/32-depth proof on a private native disk, not a media decoder."""
import argparse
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
from smoke import Minik, free_pages
from minikwm import Monitor, pixel, provision, screenshot, send, upgrade

ROOT = Path(__file__).resolve().parent.parent
helpers = runpy.run_path(str(ROOT / "tools/graphical-browser.py"))
key, text, drain = (helpers[name] for name in ("key", "text", "drain"))
font = runpy.run_path(str(ROOT / "tools/graphical-terminal.py"))["native_font"](16)
PAGES = {
    "/rich": (b"<p id='out' style='margin:0'>Waiting</p><button id='go'>Change</button>"
              b"<script>let state={list:[1,2],position:1.25};let alias=state.list;"
              b"alias.push(3);let sum=alias[0]+alias[1]+alias[2];"
              b"document.getElementById('out').textContent='Objects '+sum+' '+state.position;"
              b"document.getElementById('go').addEventListener('click',function(event){"
              b"let item=alias.pop();document.getElementById('out').textContent='Clicked '+item;});</script>"),
    "/depth": (b"<p style='margin:0'>Depth preserved</p>"
               b"<script>function recurse(){return recurse();}recurse();</script>"),
    "/arrows": (b"<p id='out' style='margin:0'>Waiting</p><a id='go' href='/not-navigated'>Stay</a>"
                b"<script>const out=document.getElementById('out');const go=document.getElementById('go');"
                b"const make=base=>value=>base+value;const add=make(4);let n=0;"
                b"setTimeout(()=>{n=add(3);out.textContent='Arrow timer '+n;},0);"
                b"go.onclick=target=>{if(target!==go){missing();}"
                b"out.textContent='Arrow click '+n;return false;};</script>"),
    "/arrow-depth": (b"<p style='margin:0'>Arrow depth safe</p>"
                     b"<script>const recurse=()=>recurse();recurse();</script>"),
    "/arrow-invalid": (b"<p id='out' style='margin:0'>Arrow syntax safe</p>"
                       b"<script>document.getElementById('out').textContent='bad';"
                       b"const invalid=()=>this.value;</script>"),
    "/malformed": (b"<p id='out' style='margin:0'>Syntax preserved</p>"
                   b"<script>document.getElementById('out').textContent='bad';let object={broken:};</script>"),
    "/scripts": (b"<p id='out' style='margin:0'>Waiting</p><button id='go'>Change</button>"
                 b"<script src='/deferred.js' defer></script>"
                 b"<script>let order='I';</script>"
                 b"<script src='/ordinary.js'></script>"
                 b"<script>order+='J';</script>"
                 b"<script src='/callback.js' defer></script>"),
    "/ordinary.js": b"order+='O';",
    "/deferred.js": b"order+='D';",
    "/callback.js": (b"order+='K';document.getElementById('out').textContent='Scripts '+order;"
                     b"document.getElementById('go').addEventListener('click',function(){"
                     b"document.getElementById('out').textContent='External click';});"),
    "/typed": (b"<p id='out' style='margin:0'>Types safe</p>"
               b"<script id='data' type='application/json' src='/not-requested.json'>{invalid}</script>"
               b"<script type='application/ld+json'>{invalid}</script>"
               b"<script type='module' src='/unsupported-module.js'></script>"
               b"<script async src='/not-requested-async.js'></script>"
               b"<script>if(document.getElementById('data').textContent!=='{invalid}'){missing();}"
               b"document.getElementById('out').textContent='Types safe';</script>"),
    "/mime": (b"<p id='out' style='margin:0'>MIME preserved</p><script src='/wrong.js'></script>"),
    "/wrong.js": b"document.getElementById('out').textContent='bad';",
    "/status": (b"<p id='out' style='margin:0'>HTTP preserved</p><script src='/404.js'></script>"),
    "/404.js": b"document.getElementById('out').textContent='bad';",
    "/utf8": (b"<p id='out' style='margin:0'>UTF8 preserved</p><script src='/utf8.js'></script>"),
    "/utf8.js": b"document.getElementById('out').textContent='bad';\xff",
    "/external-syntax": (b"<p id='out' style='margin:0'>Syntax preserved</p>"
                         b"<script src='/malformed.js'></script>"),
    "/malformed.js": b"document.getElementById('out').textContent='bad';import value from './dep.js';",
    "/reset": b"<p id='out' style='margin:0'>Reset safe</p><button id='go'>No callback</button>",
    "/capacity": (b"<p id='out' style='margin:0'>Capacity safe</p><script src='/capacity.js'></script>"),
    "/capacity.js": b" " * (96 * 1024),
    "/requests": (b"<p id='out' style='margin:0'>Requests safe</p>"
                  + b"<script src='/empty.js'></script>" * 9),
    "/empty.js": b"",
    "/missing-src": (b"<p id='out' style='margin:0'>Source safe</p>"
                     b"<script src=''>document.getElementById('out').textContent='bad';</script>"),
    "/retirement": (b"<p id='out' style='margin:0'>Retiring</p><button id='go'>Change</button>"
                    b"<script id='data' type='application/json'>{original}</script>"
                    b"<script src='/root.js'></script>"
                    + b"<script src='/retire.js'></script>" * 3
                    + b"<script src='/after-retirement.js'></script>"),
    "/root.js": (b"document.getElementById('go').addEventListener('click',function(){"
                 b"document.getElementById('out').textContent='Retained click';});"),
    "/retire.js": (b" " * 40000
                   + b"document.getElementById('out').textContent='bad';import value from './dep.js';"),
    "/after-retirement.js": (b" " * 20000
                             + b"if(document.getElementById('data').textContent!=='{original}'){missing();}"
                             b"document.getElementById('out').textContent='Retired safe';"),
    "/runtime-root": (b"<p id='out' style='margin:0'>Runtime safe</p><button id='go'>Change</button>"
                      b"<script src='/runtime-root.js'></script><script src='/retire.js'></script>"
                      b"<script src='/empty.js'></script>"),
    "/runtime-root.js": (b"document.getElementById('go').addEventListener('click',function(){"
                         b"document.getElementById('out').textContent='Runtime root';});missing();"),
    "/unsupported-module.js": b"class Unsupported {}",
    "/modules": (b"<style>#menu a{display:none}#menu.open a{display:inline}"
                 b".slide{display:none}.slide.active{display:block;width:64px;height:20px}</style>"
                 b"<p id='out' style='margin:0'>Waiting</p>"
                 b"<nav id='menu'><button id='toggle' aria-expanded='false'>Menu</button>"
                 b"<a id='stay' href='/not-navigated'>Stay</a></nav>"
                 b"<section id='gallery'><button id='next'>Next</button>"
                 b"<button id='previous'>Previous</button>"
                 b"<span class='slide active' style='background:#e71f33'></span>"
                 b"<span class='slide' style='background:#1dc53d'></span>"
                 b"<span class='slide' style='background:#2559df'></span></section>"
                 b"<noscript><img src='/not-requested-fallback.png'><p>Fallback</p></noscript>"
                 b"<script type='module' src='/modules/ui.js'></script>"
                 b"<script type='module' src='/modules/./ui.js'></script>"
                 b"<script nomodule>document.getElementById('out').textContent='bad';</script>"
                 b"<script type='module'>import {executions} from './modules/ui.js';"
                 b"if(executions!==1){missing();}</script>"),
    "/modules/state.js": (b"export let position=1;"
                         b"export function advance(delta){position+=delta;"
                         b"if(position>3){position=1;}if(position<1){position=3;}}"),
    "/modules/ui.js": (b"import {position,advance} from './state.js';export let executions=0;executions++;"
                      b"const out=document.getElementById('out');const menu=document.getElementById('menu');"
                      b"const slides=document.getElementById('gallery').querySelectorAll('.slide');"
                      b"function show(){slides.forEach((slide,index)=>{"
                      b"slide.classList.toggle('active',index===position-1);"
                      b"if(index===position-1){slide.setAttribute('aria-hidden','false');}"
                      b"else{slide.setAttribute('aria-hidden','true');}});}"
                      b"document.addEventListener('click',event=>{"
                      b"const target=event.target.closest('button, a');if(target===null){return;}"
                      b"if(target.id==='stay'){event.preventDefault();out.textContent='Cancelled';return;}"
                      b"if(target.id==='toggle'){const open=menu.classList.toggle('open');"
                      b"if(open){target.setAttribute('aria-expanded','true');out.textContent='Menu open';}"
                      b"else{target.setAttribute('aria-expanded','false');out.textContent='Menu closed';}return;}"
                      b"if(target.id==='next'){advance(1);}else if(target.id==='previous'){advance(-1);}else{return;}"
                      b"show();out.textContent='Gallery '+position;});"
                      b"show();out.textContent='Module ready';"),
    "/module-link": (b"<p id='out' style='margin:0'>Module link safe</p>"
                     b"<script type='module' src='/modules/missing.js'></script>"),
    "/modules/missing.js": (b"import {missing} from './state.js';"
                           b"document.getElementById('out').textContent='bad';"),
    "/module-cycle": (b"<p id='out' style='margin:0'>Waiting</p>"
                      b"<script type='module' src='/modules/cycle-a.js'></script>"),
    "/modules/cycle-a.js": (b"import {answer} from './cycle-b.js';export function value(){return 7;}"
                           b"document.getElementById('out').textContent='Cycles '+answer;"),
    "/modules/cycle-b.js": b"import {value} from './cycle-a.js';export let answer=value();",
    "/legacy": (b"<p id='out' style='margin:0'>Legacy ready</p><a id='go' href='/not-navigated'>Stay</a>"
                b"<script>const go=document.getElementById('go');go.onclick=function(target){"
                b"if(target!==go){missing();}document.getElementById('out').textContent='Legacy click';return false;};"
                b"go.addEventListener('click',function(event){if(!event.defaultPrevented){missing();}});</script>"),
    "/module-origin": (b"<p id='out' style='margin:0'>Origin safe</p>"
                       b"<script type='module'>import 'https://cross.invalid/module.js';"
                       b"document.getElementById('out').textContent='bad';</script>"),
    "/module-fragment": (b"<p id='out' style='margin:0'>Fragment safe</p>"
                         b"<script type='module'>import './modules/state.js#different';"
                         b"document.getElementById('out').textContent='bad';</script>"),
}


class Handler(socketserver.BaseRequestHandler):
    def handle(self):
        self.request.settimeout(15)
        request = bytearray()
        while b"\r\n\r\n" not in request:
            data = self.request.recv(1024)
            assert data and len(request) + len(data) <= 4096
            request.extend(data)
        method, target, _ = request.split(b"\r\n", 1)[0].split(b" ")
        assert method == b"GET"
        target = target.decode()
        self.server.requests.append(target)
        mime = b"application/javascript; charset=utf-8" if target.endswith(".js") else b"text/html"
        if target == "/wrong.js":
            mime = b"application/json"
        self.request.sendall(response(PAGES[target], code=b"404 Not Found" if target == "/404.js" else b"200 OK",
                                      extra=b"Content-Type: " + mime + b"\r\n"))


def words(image, value):
    width = len(font["O"][0])
    for col, char in enumerate(value):
        for y, row in enumerate(font[char]):
            for x, alpha in enumerate(row):
                expected = tuple((255 * (255 - alpha) + fg * alpha + 127) // 255
                                 for fg in (21, 52, 72))
                actual = pixel(image, 112 + col * width + x, 172 + y)
                assert actual == expected, (value, col, x, y, actual, expected)

def gallery(image, active):
    colors = [bytes((231, 31, 51)), bytes((29, 197, 61)), bytes((37, 89, 223))]
    pixels = image[2]
    counts = [sum(pixels[i:i + 3] == color for i in range(0, len(pixels), 3)) for color in colors]
    assert counts[active] >= 64 * 20 and all(count < 64 * 20 for i, count in enumerate(counts) if i != active), counts


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--evidence", type=Path, required=True)
    parser.add_argument("--cpus", type=int, choices=(2, 4), default=2)
    parser.add_argument("--desktop-depth-only", action="store_true",
                        help="Check ordinary/arrow depth limits and reclamation with the explicit web-font desktop profile")
    args = parser.parse_args()
    args.evidence.mkdir(parents=True, exist_ok=True)
    root = Path(tempfile.mkdtemp(prefix=f"js-{args.cpus}-", dir=args.evidence)).resolve()
    blank, disk = root / "blank.img", root / "js.img"
    provision(blank)
    guest = Minik(iso=args.iso, disk=blank, network=False, cpus=args.cpus)
    try:
        guest.until("minik> ", timeout=90)
        guest.halt()
    finally:
        (root / "format.log").write_bytes(guest.transcript)
        guest.close()
    binary = root / "minikwm.elf"
    subprocess.run(["x86_64-linux-gnu-objcopy", "--strip-all", args.out / "minikwm", binary], check=True)
    upgrade(blank, disk, additions=[f"/data/minikwm={binary}"])
    server = socketserver.ThreadingTCPServer(("127.0.0.1", 0), Handler)
    server.requests = []
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    guest = Minik(iso=args.iso, disk=disk, qmp=root / "qmp.sock", cpus=args.cpus)
    monitor = None
    try:
        guest.until("minik> ", timeout=90)
        baseline = free_pages(guest.command("mem"))
        monitor = Monitor(root / "qmp.sock")
        send(guest, "/data/minikwm browser" + (" --desktop-profile" if args.desktop_depth_only else ""))
        guest.until("browser: ready", timeout=90)
        time.sleep(0.4)

        loaded = 0
        def page(path, status, label, name):
            nonlocal loaded
            if loaded >= 17:
                drain(guest)
                key(monitor, "b")
                guest.until("status=PAGE LOADED", timeout=90)
            drain(guest)
            key(monitor, "ctrl", "l")
            text(monitor, f"http://10.0.2.2:{server.server_address[1]}{path}")
            drain(guest)
            key(monitor, "ret")
            guest.until(status, timeout=90)
            time.sleep(0.35)
            image = screenshot(monitor, root / f"{name}.ppm")
            words(image, label)
            loaded += 1
            return image

        if args.desktop_depth_only:
            page("/rich", "status=PAGE LOADED", "Objects 6 1.25", "objects")
            page("/depth", "JS ERROR: recursion budget exceeded", "Depth preserved", "depth32")
            page("/arrows", "status=PAGE LOADED", "Arrow timer 7", "arrows")
            page("/arrow-depth", "JS ERROR: recursion budget exceeded", "Arrow depth safe", "arrow-depth32")
            drain(guest)
            key(monitor, "f10")
            guest.until("minikwm: stopped", timeout=90)
            guest.until("minik> ", timeout=90)
            assert free_pages(guest.command("mem")) == baseline
            guest.halt()
            (root / "evidence.json").write_text(json.dumps(dict(
                cpus=args.cpus, native_stack_bytes=65536, explicit_desktop_profile=True,
                baseline_free_pages=baseline, final_free_pages=baseline,
                checks=["ordinary and arrow 32-depth errors preserve native pixels",
                        "object/array/decimal pixels and arrow timer pixels",
                        "exact process page reclamation"]), indent=2) + "\n")
            print(f"PASS native desktop JS depth {args.cpus}CPU: {root}", flush=True)
            return

        page("/rich", "status=PAGE LOADED", "Objects 6 1.25", "01-objects-decimals")
        drain(guest)
        key(monitor, "ret")
        guest.until("status=PAGE LOADED", timeout=90)
        time.sleep(0.35)
        words(screenshot(monitor, root / "02-array-click.ppm"), "Clicked 3")
        page("/depth", "JS ERROR: recursion budget exceeded", "Depth preserved", "03-depth32")
        page("/malformed", "JS ERROR: syntax error", "Syntax preserved", "04-no-prefix-effects")
        page("/scripts", "status=PAGE LOADED", "Scripts IOJDK", "05-script-order")
        assert server.requests[-4:] == ["/scripts", "/ordinary.js", "/deferred.js", "/callback.js"]
        drain(guest)
        key(monitor, "ret")
        guest.until("status=PAGE LOADED", timeout=90)
        time.sleep(0.35)
        words(screenshot(monitor, root / "06-external-click.ppm"), "External click")
        page("/reset", "status=PAGE LOADED", "Reset safe", "07-reset")
        drain(guest)
        key(monitor, "ret")
        guest.until("status=PAGE LOADED", timeout=90)
        time.sleep(0.35)
        words(screenshot(monitor, root / "08-no-stale-callback.ppm"), "Reset safe")
        page("/typed", "JS ERROR: unsupported syntax/API", "Types safe", "09-types")
        assert "/unsupported-module.js" in server.requests
        assert all("not-requested" not in path for path in server.requests)
        page("/mime", "JS LOAD ERROR: script MIME must be JavaScript", "MIME preserved", "10-mime")
        page("/status", "JS LOAD ERROR: HTTP status rejected (404)", "HTTP preserved", "11-status")
        page("/utf8", "JS LOAD ERROR: invalid UTF-8", "UTF8 preserved", "12-utf8")
        page("/external-syntax", "JS ERROR: unsupported syntax/API", "Syntax preserved", "13-external-syntax")
        assert "/dep.js" not in server.requests
        page("/capacity", "JS LOAD ERROR: page string budget exceeded", "Capacity safe", "14-capacity")
        page("/requests", "JS LOAD ERROR: script request limit 8", "Requests safe", "15-requests")
        assert server.requests.count("/empty.js") == 8
        page("/missing-src", "JS LOAD ERROR: empty script src", "Source safe", "16-empty-src")
        page("/retirement", "JS ERROR: unsupported syntax/API", "Retired safe", "17-parse-retirement")
        assert server.requests[-6:] == ["/retirement", "/root.js", "/retire.js", "/retire.js",
                                       "/retire.js", "/after-retirement.js"]
        drain(guest)
        key(monitor, "ret")
        guest.until("JS ERROR: unsupported syntax/API", timeout=90)
        time.sleep(0.35)
        words(screenshot(monitor, root / "18-prior-root.ppm"), "Retained click")
        page("/runtime-root", "JS ERROR: unknown identifier", "Runtime safe", "19-runtime-residency")
        drain(guest)
        key(monitor, "ret")
        guest.until("JS ERROR: unknown identifier", timeout=90)
        time.sleep(0.35)
        words(screenshot(monitor, root / "20-runtime-root.ppm"), "Runtime root")
        gallery(page("/modules", "status=PAGE LOADED", "Module ready", "21-module-menu-gallery"), 0)
        assert server.requests[-3:] == ["/modules", "/modules/ui.js", "/modules/state.js"]
        for index, (label, name) in enumerate([("Menu open", "22-menu-open"), ("Cancelled", "23-cancelled-anchor"),
                                               ("Gallery 2", "24-gallery-next"), ("Gallery 1", "25-gallery-previous")]):
            drain(guest)
            key(monitor, "ret")
            guest.until("status=PAGE LOADED", timeout=90)
            time.sleep(0.35)
            image = screenshot(monitor, root / f"{name}.ppm")
            words(image, label)
            gallery(image, 1 if label == "Gallery 2" else 0)
            if index < 3:
                key(monitor, "tab")
        for _ in range(3):
            key(monitor, "k")
        drain(guest)
        key(monitor, "ret")
        guest.until("status=PAGE LOADED", timeout=90)
        time.sleep(0.35)
        words(screenshot(monitor, root / "26-menu-close.ppm"), "Menu closed")
        assert "/not-navigated" not in server.requests
        assert "/not-requested-fallback.png" not in server.requests
        page("/module-link", "JS ERROR: unknown identifier", "Module link safe", "27-module-link-no-effects")
        page("/module-cycle", "status=PAGE LOADED", "Cycles 7", "28-module-cycle")
        page("/reset", "status=PAGE LOADED", "Reset safe", "29-module-reset")
        drain(guest)
        key(monitor, "ret")
        guest.until("status=PAGE LOADED", timeout=90)
        time.sleep(0.35)
        words(screenshot(monitor, root / "30-module-no-stale-callback.ppm"), "Reset safe")
        page("/legacy", "status=PAGE LOADED", "Legacy ready", "31-legacy-onclick")
        drain(guest)
        key(monitor, "ret")
        guest.until("status=PAGE LOADED", timeout=90)
        time.sleep(0.35)
        words(screenshot(monitor, root / "32-legacy-click.ppm"), "Legacy click")
        assert "/not-navigated" not in server.requests
        page("/module-origin", "JS LOAD ERROR: cross-origin modules require unsupported CORS", "Origin safe", "33-module-origin")
        assert server.requests[-1] == "/module-origin"
        page("/module-fragment", "JS LOAD ERROR: module URL fragments are unsupported", "Fragment safe", "34-module-fragment")
        assert server.requests[-1] == "/module-fragment"
        page("/arrows", "status=PAGE LOADED", "Arrow timer 7", "35-arrow-closure-timer")
        drain(guest)
        key(monitor, "ret")
        guest.until("status=PAGE LOADED", timeout=90)
        time.sleep(0.35)
        words(screenshot(monitor, root / "36-arrow-legacy-click.ppm"), "Arrow click 7")
        assert "/not-navigated" not in server.requests
        page("/arrow-depth", "JS ERROR: recursion budget exceeded", "Arrow depth safe", "37-arrow-depth32")
        page("/arrow-invalid", "JS ERROR: unsupported syntax/API", "Arrow syntax safe", "38-arrow-no-prefix-effects")
        page("/reset", "status=PAGE LOADED", "Reset safe", "39-arrow-reset")
        drain(guest)
        key(monitor, "ret")
        guest.until("status=PAGE LOADED", timeout=90)
        time.sleep(0.35)
        words(screenshot(monitor, root / "40-arrow-no-stale-callback.ppm"), "Reset safe")
        drain(guest)
        key(monitor, "f10")
        guest.until("minikwm: stopped", timeout=90)
        guest.until("minik> ", timeout=90)
        assert free_pages(guest.command("mem")) == baseline
        peaks = re.findall(rb"browser: memory owned=(\d+) peak=(\d+)", guest.transcript)
        assert peaks and max(int(p[1]) for p in peaks) <= 512
        result = dict(cpus=args.cpus, native_stack_bytes=65536, requests=server.requests,
                      peak_owned_frames=max(int(p[1]) for p in peaks),
                      baseline_free_pages=baseline, final_free_pages=baseline,
                      checks=["object/array/decimal pixels", "PS/2 array mutation callback pixels",
                              "32-depth recursion error preserves native page",
                              "malformed object syntax executes no prefix", "exact process page reclamation"])
        result["checks"] += ["external classic/defer source order and shared bindings",
                             "external-source callback pixels survive later fetches",
                             "navigation removes prior callback roots",
                             "JSON/LD+JSON are not evaluated or requested",
                             "unsupported module syntax reports an error; async rejects before network",
                             "external MIME/status/UTF-8/syntax/capacity errors preserve DOM",
                             "eight-request cap and empty src does not evaluate inline",
                             "120000+ transferred malformed source bytes retire within unchanged pool",
                             "prior callbacks and raw HTML data survive failed-source reuse",
                             "runtime-error callback roots survive later failed-source reuse",
                             "same-origin static module graph fetch/dependency order and canonical evaluate-once cache",
                             "native PS/2 delegated menu open/close and imported live gallery next/previous pixels",
                             "recascade shows exactly the active 64x20 colored slide; menu link appears only while open",
                             "preventDefault cancels anchor navigation; classes/aria attrs mutate",
                             "enabled noscript does not fetch fallback assets; nomodule is skipped",
                             "missing-export linking runs no module effects; cyclic exported function hoisting",
                             "navigation retires module listener roots",
                             "legacy onclick receives DOM identity and false cancels navigation before event listeners"]
        result["checks"] += ["cross-origin and fragmented module URLs reject before fetch/effects"]
        result["checks"] += ["ordinary arrows capture lexical values and run actual deferred timers",
                             "module arrows drive delegated menu and NodeList gallery callbacks",
                             "arrow legacy onclick preserves DOM identity and false cancellation",
                             "arrow recursion rejects at unchanged32 depth and syntax rejects before effects",
                             "navigation retires arrow callback/timer roots"]
        (root / "evidence.json").write_text(json.dumps(result, indent=2) + "\n")
        guest.halt()
        print(f"PASS native JS {args.cpus}CPU: {root}", flush=True)
    finally:
        if monitor:
            monitor.close()
        (root / "serial.log").write_bytes(guest.transcript)
        guest.close()
        server.shutdown()
        server.server_close()
        thread.join(timeout=5)


if __name__ == "__main__":
    main()
