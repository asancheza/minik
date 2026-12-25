"""Shared framebuffer proof for the own DOM/CSS/JS browser (no host rendering)."""
import json
import re
import runpy
import subprocess
import time
from pathlib import Path

from smoke import Minik, ROOT, contains, free_pages
from minikwm import Monitor, provision, upgrade, screenshot, send, pixel, move, mouse


def proof(args, root, iso, binary, server, tls=False, invalid=None):
    helpers = runpy.run_path(str(ROOT / "tools/graphical-browser.py"))
    key, text, drain, glyphs = (helpers[name] for name in ("key", "text", "drain", "glyphs"))
    native_font = runpy.run_path(str(ROOT / "tools/graphical-terminal.py"))["native_font"]
    blank, disk = root / "blank.img", root / "browser.img"
    provision(blank)
    guest = Minik(iso=iso, disk=blank, network=False, cpus=args.cpus)
    try:
        guest.until("minik> ", timeout=90)
        guest.halt()
    finally:
        (root / "format.log").write_bytes(guest.transcript)
        guest.close()
    stripped = root / "minikwm.elf"
    subprocess.run(["x86_64-linux-gnu-objcopy", "--strip-all", binary, stripped], check=True)
    upgrade(blank, disk, additions=[f"/data/minikwm={stripped}"])
    guest = Minik(iso=iso, disk=disk, qmp=root / "qmp.sock", cpus=args.cpus,
                  capture=str(root.relative_to(ROOT / "build") / "network.pcap"))
    qmp = None
    font = glyphs()
    fonts = {}
    page_x, page_y, page_width, page_height = 112, 172, 1056, 446
    base = f"{'https' if tls else 'http'}://10.0.2.2:{server.port}"
    checks = []
    try:
        guest.until("minik> ", timeout=90)
        baseline = free_pages(guest.command("mem"))
        qmp = Monitor(root / "qmp.sock")

        def launch(background=False):
            send(guest, "/data/minikwm browser" + (" &" if background else ""))
            output = guest.until("browser: ready", timeout=90)
            time.sleep(0.4)
            return output

        def capture(name):
            time.sleep(0.35)
            return screenshot(qmp, root / f"{name}.ppm")

        def action(codes, expected):
            drain(guest)
            key(qmp, *codes)
            output = guest.until(expected, timeout=90)
            time.sleep(0.15)
            return output

        def url(path, expected="status=PAGE LOADED", absolute=False):
            drain(guest)
            key(qmp, "ctrl", "l")
            text(qmp, path if absolute else base + path)
            drain(guest)
            key(qmp, "ret")
            output = guest.until(expected, timeout=90)
            time.sleep(0.25)
            return output

        def find(image, value, color, size=16):
            if size not in fonts:
                fonts[size] = native_font(size)
            atlas = fonts[size]
            cell_height, cell_width = len(atlas[value[0]]), len(atlas[value[0]][0])
            marked = next((dx, dy) for dy, row in enumerate(atlas[value[0]])
                          for dx, alpha in enumerate(row) if alpha == 255)
            width, height, _ = image
            for y in range(page_y, min(page_y + page_height - cell_height + 1, height)):
                for x in range(page_x, min(page_x + page_width - len(value)*cell_width + 1, width)):
                    dx, dy = marked
                    if pixel(image, x + dx, y + dy) != color:
                        continue
                    valid = True
                    for col, char in enumerate(value):
                        background = pixel(image, x + (col+1)*cell_width - 1, y + cell_height - 1)
                        for dy, row in enumerate(atlas[char]):
                            for dx, alpha in enumerate(row):
                                expected = tuple((bg*(255-alpha)+fg*alpha+127)//255
                                                 for bg, fg in zip(background, color))
                                if pixel(image, x + col*cell_width + dx, y + dy) != expected:
                                    valid = False
                                    break
                            if not valid:
                                break
                        if not valid:
                            break
                    if valid:
                        return x, y
            raise AssertionError(f"{value!r} not in actual native grayscale glyph pixels ({color}, size {size})")

        def label(image, value):
            matches = helpers["matches"]
            return any(matches(image, value, 76 + col*6, y, font, (176, 0, 0))
                       for y in range(page_y + page_height + 6, page_y + page_height + 42, 9)
                       for col in range(170-len(value)))

        def stop():
            action(["f10"], "minikwm: stopped")
            guest.until("minik> ", timeout=90)
            assert free_pages(guest.command("mem")) == baseline, "owned pages not retired exactly"

        launch()
        action(["esc"], "status=URL EDIT CANCELLED")
        action(["r"], "status=URL EDIT CANCELLED")
        assert not server.requests
        url("/engine")
        image = capture("01-own-engine")
        # Cascade inline precedence, nested box color/geometry and script arithmetic.
        find(image, "Computed", (128, 64, 32))
        find(image, "10", (128, 64, 32))
        assert pixel(image, page_x+4, page_y+4) == (51, 68, 102), "native CSS border geometry"
        assert pixel(image, page_x+8, page_y+8) == (232, 238, 248), "native nested CSS background"
        assert pixel(image, page_x+1, page_y+1) == (244, 247, 251), "actual body background"
        assert server.requests[-1] == "/engine"
        checks.append("nested DOM / CSS per-property cascade / geometry / real script arithmetic")
        # Initial keyboard selection is the actual script-bearing button.
        action(["ret"], "status=PAGE LOADED")
        clicked = capture("02-js-key-event")
        result = find(clicked, "Clicked", (128, 64, 32))
        find(clicked, "11", (128, 64, 32))
        assert pixel(clicked, result[0]-1, result[1]-1) == (36, 160, 96), "JS style mutation not painted"
        checks.append("PS/2 Enter invokes parsed callback / text and style pixels")
        # Real mouse activation, not a simulated fixture action.
        button = find(clicked, "Run DOM event", (255, 255, 255))
        move(qmp, button[0] + 10 - 640, button[1] + 5 - 400)
        drain(guest)
        mouse(qmp, button=True)
        guest.until("status=PAGE LOADED", timeout=90)
        mouse(qmp, button=False)
        mouse_image = capture("03-js-mouse-event")
        find(mouse_image, "12", (128, 64, 32))
        checks.append("native PS/2 mouse hit-test invokes actual DOM listener")
        action(["down"], "selected=1")
        action(["ret"], "status=PAGE LOADED")
        find(capture("04-relative-link"), "Relative", (21, 52, 72), size=32)
        assert server.requests[-1] == "/dir/next?x=1&y=2"
        count = len(server.requests)
        action(["ret"], "status=PAGE LOADED")
        assert len(server.requests) == count
        action(["b"], "history=0")
        find(capture("05-history"), "10", (128, 64, 32))
        count = server.requests.count("/engine")
        action(["r"], "status=PAGE LOADED")
        assert server.requests.count("/engine") == count + 1
        action(["down"], "selected=1")
        action(["pgdn"], f"scroll={page_height}")
        scrolled = capture("06-scroll")
        find(scrolled, "Native scroll", (21, 52, 72))
        action(["ret"], "status=PAGE LOADED")
        action(["b"], f"scroll={page_height}")
        restored = capture("07-restored-scroll")
        # Cursor moved over page: compare outside actual cursor rectangle.
        for y in range(page_y, page_y + page_height):
            for x in range(page_x, page_x + page_width):
                if not (button[0] <= x <= button[0]+30 and button[1] <= y <= button[1]+30):
                    assert pixel(scrolled,x,y)==pixel(restored,x,y)
        action(["pgup"], "scroll=0")
        for _ in range(10):
            action(["pgdn"], "status=PAGE LOADED")
        find(capture("07-created-node"), "Created by JavaScript", (21, 52, 72))
        url("/engine-malformed")
        malformed = capture("08-js-malformed")
        find(malformed, "Unchanged by bad JS", (21, 52, 72))
        assert label(malformed, "JS ERROR: syntax error")
        url("/engine-loop")
        loop = capture("09-js-budget")
        find(loop, "Budget preserved", (21, 52, 72), size=24)
        assert label(loop, "operation budget exceeded")
        url("/engine-recursion")
        recursion = capture("09-js-recursion")
        find(recursion, "Recursion kept page", (21,52,72))
        assert label(recursion, "recursion budget exceeded")
        url("/engine-css")
        cascade = capture("10-css-specificity")
        find(cascade, "Specific cascade", (255, 0, 0))
        url("/engine-external")
        external = capture("11-external-diagnostic")
        assert label(external, "EXTERNAL NOT LOADED 2")
        assert "/not-loaded.css" not in server.requests and "/not-loaded.js" not in server.requests
        checks.append("malformed JS before effects / infinite-loop budget / external omission diagnostics in pixels")
        url("/engine")
        # Focus isolation and explicit transport/MIME failures preserve actual page.
        action(["f6"], "focus=0")
        drain(guest)
        key(qmp, "ctrl", "l")
        text(qmp, "forbidden")
        key(qmp, "ret")
        action(["f6"], "focus=1")
        action(["f6"], "focus=2")
        for path, diagnostic in [("/bad","malformed"),("/short","truncated HTTP response"),
                                 ("/over","budget exceeded"),("/gzip","unsupported HTTP"),
                                 ("/binary","unsupported Content-Type"),("/loop","too many HTTP redirects")]:
            expected = "status=ERROR (PAGE UNCHANGED)" if path == "/bad" else diagnostic
            url(path, expected)
            failed = capture("error-" + path[1:])
            assert label(failed,"ERROR (PAGE UNCHANGED)")
            find(failed,"Computed",(128,64,32))
        url("file:///bad","invalid URL",absolute=True)
        if tls:
            url("/downgrade","refusing HTTPS to HTTP redirect")
            url(f"https://10.0.2.2:{invalid.port}/start","certificate flags 0x00000001",absolute=True)
            assert not invalid.requests
        url("/missing","status=HTTP ERROR 404")
        missing = capture("12-http404")
        find(missing,"Missing native page",(21,52,72),size=32)
        assert label(missing,"HTTP ERROR 404")
        url("/plain")
        plain = capture("13-plain")
        find(plain,"Plain <not markup>",(21,52,72))
        url("/rows","PAGE ERROR: DOM node budget exceeded")
        assert label(capture("14-dom-budget"),"TRUNCATED")
        url("/links","64 INTERACTIVE ELEMENTS")
        assert label(capture("15-link-budget"),"TRUNCATED")
        drain(guest)
        key(qmp, "ctrl", "l")
        text(qmp, base + "/slow")
        drain(guest)
        key(qmp, "ret")
        assert label(capture("15-loading"), "LOADING: SYNCHRONOUS HTTP/TLS")
        guest.until("status=PAGE LOADED", timeout=90)
        find(capture("15-loaded"), "Slow native", (21,52,72), size=32)
        stop()
        launch()
        url("/cycle")
        for depth in range(1,17):
            action(["ret"],f"history={depth} ")
        count=server.requests.count("/cycle")
        action(["ret"],"HISTORY FULL (16)")
        assert server.requests.count("/cycle")==count
        stop()
        launch()
        url("http://10.0.2.2:1/","status=ERROR (PAGE UNCHANGED)",absolute=True)
        url("/engine")
        stop()
        launched=launch(True)
        pid=int(re.search(r"display: acquired pid=(\d+)",launched)[1])
        drain(guest)
        live_memory=guest.command("mem")
        live=re.search(r"pages: total=(\d+) free=(\d+) processes=(\d+)",live_memory)
        assert live and int(live[3])==4,live_memory
        live_free_pages=int(live[2])
        guest.command(f"kill {pid}",timeout=90)
        assert free_pages(guest.command("mem"))==baseline
        launch()
        url("/engine")
        find(capture("16-after-kill"),"Computed",(128,64,32))
        stop()
        contains(guest.command("cat /etc/motd"),"our own Rust kernel")
        contains(guest.command("probe irq"),"disk-line=")
        checks.append("HTTP/TLS/history/scroll/focus/failure/kill/reacquisition/exact pages preserved")
        result=dict(cpus=args.cpus,tls=tls,checks=checks,baseline_free_pages=baseline,
                    final_free_pages=baseline,requests=server.requests,
                    browser_live_page_delta=baseline-live_free_pages,
                    private_iso=str(iso),private_disk=str(disk))
        snapshots=re.findall(rb"browser: memory owned=(\d+) peak=(\d+) headroom=(\d+)",guest.transcript)
        assert snapshots, "actual per-process owned-frame diagnostic missing"
        result["peak_observed_owned_frames"]=max(int(s[1]) for s in snapshots)
        result["minimum_observed_default_cap_headroom"]=min(int(s[2]) for s in snapshots)
        (root/"evidence.json").write_text(json.dumps(result,indent=2)+"\n")
        guest.halt()
        print(f"PASS native own web engine {args.cpus}CPU TLS={tls}: {root}",flush=True)
        return result
    except Exception:
        print(guest.transcript.decode(errors="replace")[-18000:],flush=True)
        raise
    finally:
        if qmp:qmp.close()
        (root/"serial.log").write_bytes(guest.transcript)
        (root/"requests.json").write_text(json.dumps(server.requests,indent=2)+"\n")
        guest.close()
