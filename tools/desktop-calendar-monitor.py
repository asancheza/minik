#!/usr/bin/env python3
"""Real native Calendar/Monitor proof on exclusively provisioned private disks."""
import argparse
import json
from pathlib import Path
import re
import runpy
import tempfile
import time

from smoke import Minik, ROOT, free_pages
from minikwm import Monitor, move, mouse, screenshot, send, provision, upgrade

keyboard = runpy.run_path(str(ROOT / "tools/graphical-terminal.py"))
keys, text = keyboard["keys"], keyboard["text"]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", type=Path, required=True)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--evidence", type=Path, required=True)
    parser.add_argument("--cpus", type=int, choices=(2, 4), default=2)
    parser.add_argument("--scale", type=int, choices=(1, 2), default=1)
    parser.add_argument("--default-profile", action="store_true")
    parser.add_argument("--light", action="store_true")
    parser.add_argument("--apps", type=int, default=11)
    parser.add_argument("--calendar-index", type=int, default=9)
    parser.add_argument("--activity-index", type=int, default=10)
    args = parser.parse_args()
    args.evidence.mkdir(parents=True, exist_ok=True)
    root = Path(tempfile.mkdtemp(prefix="calendar-monitor-", dir=args.evidence)).resolve()
    blank, disk = root / "blank.img", root / "desktop.img"
    assert args.binary.stat().st_size <= 1024 * 1024
    qemu_args = ["-vga", "std", "-global", "VGA.vgamem_mb=32",
                 "-global", "VGA.xres=2560", "-global", "VGA.yres=1600"] if args.scale == 2 else []
    options = dict(iso=args.iso, network=False, cpus=args.cpus, qemu_args=qemu_args,
                   rtc="base=2026-12-26T12:00:00")
    provision(blank)
    guest = Minik(disk=blank, **options)
    try:
        guest.until("minik> ", timeout=90)
        guest.halt()
    finally:
        guest.close()
    additions = [
        f"/data/minikwm={args.binary}",
        f"/data/mono-large.bin={ROOT/'apps/assets/mono-large.bin'}",
        f"/data/inter-gray-32.bin={ROOT/'apps/assets/inter-gray-32.bin'}"]
    if args.light:
        prefs = root / "desktop.prefs"
        prefs.write_bytes(b"MDP1\x01\x00\x01\n")
        additions.append(f"/data/desktop.prefs={prefs}")
    upgrade(blank, disk, version=4, additions=additions)
    guest = Minik(disk=disk, qmp=root / "qmp.sock", **options)
    qmp = None
    position = [640, 400]
    snapshots = []

    def expect(marker):
        return guest.until(marker, timeout=120)

    def painted():
        expect("minikwm: repaint complete")

    def click(x, y):
        move(qmp, (x - position[0]) * args.scale, (y - position[1]) * args.scale)
        position[:] = [x, y]
        mouse(qmp, button=True)
        mouse(qmp, button=False)

    def image(name):
        shot = screenshot(qmp, root / f"{name}.ppm")
        assert shot[:2] == (1280 * args.scale, 800 * args.scale)
        snapshots.append(name)

    def dock(index):
        step = min(76, (1280 - 24) // (args.apps + 1))
        click((1280 - step * (args.apps + 1)) // 2 + (index + 1) * step + (step - 12) // 2, 718)

    def date(value):
        expect(f"calendar-ui: date={value}")

    def arrow(code, value):
        keys(qmp, code)
        date(value)
        painted()

    def type_text(value, field="draft", prefix=""):
        # Synchronize actual PS/2 presses with native repaint acknowledgments;
        # fixed host sleeps are not a reliable input-speed assumption at scale2.
        for character in value:
            text(qmp, character)
            prefix += character
            expect(f"{field}={prefix}")
            painted()

    try:
        expect("minik> ")
        baseline = free_pages(guest.command("mem"))
        qmp = Monitor(root / "qmp.sock")
        launch = "/data/minikwm --loop apps --trace"
        if not args.default_profile:
            launch += " --desktop-profile"
        if args.scale == 2:
            launch += " --scale 2"
        send(guest, launch)
        expect("(ESC exits)")
        image("eleven-app-registry")
        keys(qmp, "home")
        for index in range(1, args.calendar_index + 1):
            keys(qmp, "right")
            expect(f"applications: menu=true selected={index}")
            painted()
        keys(qmp, "ret")
        date("2026-12-26")
        expect("applications: opened Calendar existing=false")
        painted()
        image("calendar-december-local")
        keys(qmp, "n")
        expect("editing=true")
        painted()
        type_text("local meeting")
        keys(qmp, "ret")
        expect("title=local meeting status=Saved locally and flushed")
        painted()
        image("calendar-event-saved")
        keys(qmp, "ret")
        expect("editing=true")
        painted()
        type_text(" edited", prefix="local meeting")
        keys(qmp, "ret")
        expect("title=local meeting edited status=Saved locally and flushed")
        painted()
        arrow("pgup", "2026-11-26")
        arrow("pgdn", "2026-12-26")
        for day in range(27, 32):
            arrow("right", f"2026-12-{day}")
        arrow("right", "2027-01-01")
        arrow("left", "2026-12-31")
        arrow("pgdn", "2027-01-31")
        arrow("pgdn", "2027-02-28")
        arrow("pgup", "2027-01-28")
        keys(qmp, "t")
        date("2026-12-26")
        painted()
        click(385, 251)
        date("2026-12-01")
        painted()
        keys(qmp, "n")
        expect("editing=true")
        painted()
        type_text("remove me")
        keys(qmp, "ret")
        expect("title=remove me status=Saved locally and flushed")
        painted()
        keys(qmp, "d")
        expect("Press D again")
        painted()
        keys(qmp, "esc")
        date("2026-12-01")
        painted()
        keys(qmp, "d")
        expect("Press D again")
        painted()
        keys(qmp, "d")
        expect("title= status=Saved locally and flushed")
        painted()
        keys(qmp, "t")
        date("2026-12-26")
        painted()
        click(116, 111)
        expect("calendar-ui: closed; saved events reload on reopen")
        painted()
        dock(args.calendar_index)
        expect("title=local meeting edited status=Local events loaded")
        expect("applications: opened Calendar existing=false")
        painted()
        image("calendar-reopened-persistent")
        click(116, 111)
        expect("calendar-ui: closed")
        painted()
        dock(args.activity_index)
        expect(f"cpus={args.cpus}")
        expect("activity-memory:")
        expect("applications: opened Activity Monitor existing=false")
        painted()
        time.sleep(1.5)
        expect("history=1")
        painted()
        image("monitor-real-counters")
        type_text("minikwm", field="query")
        image("monitor-native-search")
        keys(qmp, "esc")
        expect("query= sort=")
        painted()
        type_text("MINIKWM", field="query")
        image("monitor-case-insensitive-search")
        keys(qmp, "esc")
        expect("query= sort=")
        painted()
        pid = re.findall(r"activity-process: pid=(\d+).* name=minikwm", guest.transcript.decode(errors="replace"))[-1]
        type_text(pid, field="query")
        image("monitor-real-pid-search")
        keys(qmp, "esc")
        expect("query= sort=")
        painted()
        type_text("zzzz", field="query")
        image("monitor-empty-search")
        keys(qmp, "esc")
        expect("query= sort=")
        painted()
        click(740, 234)
        expect("sort=3 descending=true")
        painted()
        keys(qmp, "tab")
        painted()
        image("monitor-owned-memory-not-rss")
        click(116, 111)
        expect("activity-ui: closed; sampling released")
        painted()
        dock(args.activity_index)
        expect("applications: opened Activity Monitor existing=false")
        painted()
        image("monitor-reopened")
        keys(qmp, "f10")
        expect("minik> ")
        final = free_pages(guest.command("mem"))
        assert final == baseline, (baseline, final)
        persisted = guest.command("cat /data/calendar.events")
        assert "2026-12-26 local meeting edited" in persisted, persisted
        guest.halt()
    finally:
        (root / "native.log").write_bytes(guest.transcript)
        if qmp:
            qmp.close()
        guest.close()
    transcript = (root / "native.log").read_text(errors="replace")
    assert "user panic:" not in transcript and "MINIK PANIC" not in transcript
    cpu_samples = re.findall(r"activity-cpu: id=(\d+) user-us=(\d+) kernel-us=(\d+) sample-us=(\d+)", transcript)
    assert cpu_samples and any(int(user) > 0 or int(kernel) > 0 for _, user, kernel, _ in cpu_samples)
    assert "name=minikwm" in transcript
    assert "filtered=1" in transcript
    result = dict(cpus=args.cpus, physical=[1280 * args.scale, 800 * args.scale],
                  binary_bytes=args.binary.stat().st_size, baseline_free=baseline,
                  final_free=final, snapshots=snapshots, native_cpu_samples=len(cpu_samples),
                  persisted_event="2026-12-26 local meeting edited", launch=launch, light=args.light)
    (root / "proof.json").write_text(json.dumps(result, indent=2) + "\n")
    print(f"PASS native Calendar/Monitor: {root}\n{json.dumps(result)}")


if __name__ == "__main__":
    main()
