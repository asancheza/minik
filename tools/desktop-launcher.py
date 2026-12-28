#!/usr/bin/env python3
"""Real native application grid/dock, retained clients and shell on a stopped private pair."""
import argparse
from datetime import datetime, timezone
import json
from pathlib import Path
import re
import runpy
import subprocess
import tempfile

from smoke import Minik, ROOT, contains, free_pages
from minikwm import Monitor, mouse, move, screenshot, pixel as raw_pixel, send

browser = runpy.run_path(str(ROOT / "tools/graphical-browser.py"))
Fixture, key, text = (browser[name] for name in ("Fixture", "key", "text"))
terminal = runpy.run_path(str(ROOT / "tools/graphical-terminal.py"))
terminal_keys, native_font, framebuffer_rows = (
    terminal[name] for name in ("keys", "native_font", "framebuffer_rows"))
provision = runpy.run_path(str(ROOT / "tools/disk-image.py"))["provision"]
upgrade = runpy.run_path(str(ROOT / "tools/upgrade-image.py"))["upgrade"]
APPS = ("Files", "Settings", "Browser", "Video", "Minesweeper", "Tetris", "Mail", "Terminal")
DOCK = ("Applications", "Files", "Browser", "Video", "Settings", "Minesweeper", "Tetris", "Mail", "Terminal")
DOCK_X = (1280 - (len(DOCK) * 76 + 24)) // 2


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", type=Path, required=True)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--clip", type=Path, required=True)
    parser.add_argument("--evidence", type=Path, required=True)
    parser.add_argument("--cpus", type=int, choices=(2, 4), default=2)
    parser.add_argument("--menus", action="store_true")
    parser.add_argument("--widgets", action="store_true")
    parser.add_argument("--trash", action="store_true")
    parser.add_argument("--scale", type=int, choices=(1, 2), default=1)
    args = parser.parse_args()
    def pixel(image, x, y):
        return raw_pixel(image, x * args.scale, y * args.scale)
    if args.scale == 2:
        original = subprocess.Popen
        def hidpi(command, **kwargs):
            if command[0] == "qemu-system-x86_64":
                command = command[:1] + ["-vga", "std", "-global", "VGA.vgamem_mb=32",
                    "-global", "VGA.xres=2560", "-global", "VGA.yres=1600"] + command[1:]
            return original(command, **kwargs)
        subprocess.Popen = hidpi
    args.evidence.mkdir(parents=True, exist_ok=True)
    root = Path(tempfile.mkdtemp(prefix="launcher-", dir=args.evidence)).resolve()
    blank, disk = root / "blank.img", root / "desktop-launcher.img"
    provision(blank)
    guest = Minik(iso=args.iso, disk=blank, network=False, cpus=args.cpus)
    try:
        guest.until("minik> ")
        guest.halt()
    finally:
        guest.close()
    binary = root / "minikwm"
    subprocess.run(["x86_64-linux-gnu-objcopy", "--strip-all", args.binary, binary], check=True)
    note = root / "note.txt"
    note.write_text("Native launcher file-manager fixture.\n")
    launch = "/data/minikwm --desktop-profile --loop --video-file /data/earth-fast.mpg --media-credit NASA-12x apps"
    if args.scale == 2:
        launch += " --scale 2"
    startup = root / "desktop-startup"
    startup.write_text(launch + "\n")
    upgrade(blank, disk, version=4, additions=[
        f"/data/minikwm={binary}", f"/data/earth-fast.mpg={args.clip.resolve()}",
        f"/data/work/note.txt={note}",
        f"/data/mono-large.bin={ROOT/'apps/assets/mono-large.bin'}",
        f"/data/inter-gray-32.bin={ROOT/'apps/assets/inter-gray-32.bin'}",
        f"/data/PL-MPEG-NOTICE={ROOT/'apps/media/NOTICE'}",
        f"/data/INTER-LICENSE={ROOT/'apps/assets/INTER-LICENSE'}",
        f"/data/DEJAVU-LICENSE={ROOT/'apps/assets/DEJAVU-LICENSE'}",
    ])
    server = Fixture()
    guest = Minik(iso=args.iso, disk=disk, cpus=args.cpus, qmp=root / "qmp.sock")
    qmp = None
    try:
        guest.until("minik> ")
        baseline = free_pages(guest.command("mem"))
        qmp = Monitor(root / "qmp.sock")
        send(guest, launch + " --trace")
        ready = guest.until("(ESC exits)", timeout=120)
        grid = screenshot(qmp, root / "00-application-grid.ppm")
        assert grid[:2] == (1280 * args.scale, 800 * args.scale)
        assert pixel(grid, 340, 300) == (60, 82, 96), pixel(grid, 340, 300)
        if args.menus:
            background = pixel(grid, DOCK_X - 10, 726)
            border = tuple((b * 75 + f * 180 + 127) // 255
                           for b, f in zip(background, (138, 139, 154)))
            translucent = tuple((b * 77 + f * 178 + 127) // 255
                                for b, f in zip(border, (36, 38, 48)))
            assert pixel(grid, DOCK_X + 4, 726) == translucent, pixel(grid, DOCK_X + 4, 726)
            assert translucent != (36, 38, 48), "Dock must retain real background contribution"
        if args.widgets:
            match = re.search(r"widgets: utc=(\d+) date=(\d+)-(\d+)-(\d+) weekday=(\d+) time=(\d+):(\d+):(\d+) CPUs: (\d+)", ready)
            assert match, ready
            stamp, year, month, day, weekday, hour, minute, second, cpus = map(int, match.groups())
            expected = datetime.fromtimestamp(stamp, timezone.utc)
            assert (year, month, day, hour, minute, second) == (expected.year, expected.month, expected.day, expected.hour, expected.minute, expected.second)
            assert weekday == (expected.weekday() + 1) % 7
            assert cpus == args.cpus
            first = (weekday + 7 - (day - 1) % 7) % 7
            cell = first + day - 1
            x = 1012 + 14 + cell % 7 * 30 + 24
            y = 238 + cell // 7 * 22 + 9
            assert pixel(grid, x, y) == (83, 125, 232), (x, y, pixel(grid, x, y))
            key(qmp, "f1")
            guest.until("applications: menu=false", timeout=120)
            guest.until("minikwm: repaint complete", timeout=120)
            screenshot(qmp, root / "desktop-real-widgets.ppm")
            key(qmp, "f1")
            guest.until("applications: menu=true", timeout=120)
            guest.until("minikwm: repaint complete", timeout=120)
        position = [640, 400]
        opened = []

        def point(x, y):
            move(qmp, (x - position[0]) * args.scale, (y - position[1]) * args.scale)
            position[:] = [x, y]

        def click():
            mouse(qmp, button=True)
            mouse(qmp, button=False)

        def open_grid(index, existing=False, initial=False):
            if not initial:
                key(qmp, "f1")
                guest.until("applications: menu=true", timeout=120)
                guest.until("minikwm: repaint complete", timeout=120)
            key(qmp, "home")
            for selected in range(1, index + 1):
                key(qmp, "right")
                guest.until(f"applications: menu=true selected={selected}", timeout=120)
                guest.until("minikwm: repaint complete", timeout=120)
            key(qmp, "ret")
            guest.until(f"applications: opened {APPS[index]} existing={str(existing).lower()}", timeout=120)
            guest.until("minikwm: repaint complete", timeout=120)
            opened.append(APPS[index])
            return screenshot(qmp, root / f"{len(opened):02}-{APPS[index].lower()}.ppm")

        def menu_execute(group, item=0):
            key(qmp, "f2")
            guest.until("menu: open=Some(0)", timeout=120)
            guest.until("minikwm: repaint complete", timeout=120)
            for selected in range(1, group + 1):
                key(qmp, "right")
                guest.until(f"menu: open=Some({selected})", timeout=120)
                guest.until("minikwm: repaint complete", timeout=120)
            for _ in range(item):
                key(qmp, "down")
                guest.until(f"menu: open=Some({group})", timeout=120)
                guest.until("minikwm: repaint complete", timeout=120)
            key(qmp, "ret")
            guest.until("menu: open=None", timeout=120)
            guest.until("minikwm: repaint complete", timeout=120)

        open_grid(0, existing=True, initial=True)
        key(qmp, "slash")
        text(qmp, "/data/work")
        key(qmp, "ret")
        guest.until("minikwm: repaint complete", timeout=120)
        if args.menus:
            menu_execute(3)
            menu_execute(3, 2)
        else:
            key(qmp, "c")
            key(qmp, "v")
        text(qmp, "/data/work/copied.txt")
        key(qmp, "ret")
        guest.until("Operation saved.", timeout=120)
        if args.menus:
            before_popup = screenshot(qmp, root / "menu-files-before-popup.ppm")
            first_row = pixel(before_popup, 1000, 230)
            second_row = pixel(before_popup, 1000, 254)
            assert first_row != second_row, "need two differently selected real Files rows"
            point(35, 20)
            click()
            guest.until("menu: open=Some(0)", timeout=120)
            guest.until("minikwm: repaint complete", timeout=120)
            point(1000, 258)
            click()
            guest.until("menu: open=None app=Files", timeout=120)
            guest.until("minikwm: repaint complete", timeout=120)
            consumed = screenshot(qmp, root / "menu-files-outside-click-consumed.ppm")
            assert pixel(consumed, 1000, 230) == first_row
            assert pixel(consumed, 1000, 254) == second_row
            # Positive control: the same press without a popup selects the other row.
            click()
            guest.until("minikwm: repaint complete", timeout=120)
            selected = screenshot(qmp, root / "menu-files-outside-click-positive-control.ppm")
            assert pixel(selected, 1000, 230) != first_row
            assert pixel(selected, 1000, 254) == first_row
            key(qmp, "up")
            guest.until("minikwm: repaint complete", timeout=120)
        trash_row = None
        if args.trash:
            visible_files = screenshot(qmp, root / "trash-files-before-widget-hide.ppm")
            trash_row = pixel(visible_files, 1000, 230)
        if args.widgets:
            menu_execute(4, 2)
            menu_execute(4, 3)
            hidden = screenshot(qmp, root / "desktop-widgets-hidden.ppm")
            assert pixel(hidden, x, y) != (83, 125, 232), "hidden calendar must not paint"
            assert any(pixel(hidden, hx, hy) == (195, 204, 225)
                       for hy in range(11, 27) for hx in range(1040, 1240)), \
                "UTC menu-bar clock must survive hiding cards"
            menu_execute(4, 3)
            shown = screenshot(qmp, root / "desktop-widgets-restored.ppm")
            assert pixel(shown, x, y) == (83, 125, 232), "restored today highlight"
        trash_node = None
        if args.trash:
            if args.widgets:
                guest.pending.clear()
                terminal_keys(qmp, "t")
                terminal_keys(qmp, "ret")
                for _ in range(2):
                    guest.until("widgets: utc=", timeout=120)
                    guest.until("\n", timeout=120)
                assert b"trash: metadata durable" not in guest.transcript, \
                    "hidden Files must not accept destructive confirmation keys"
            point(DOCK_X + 44 + DOCK.index("Files") * 76, 708)
            click()
            guest.until("applications: opened Files existing=true", timeout=120)
            guest.until("minikwm: repaint complete", timeout=120)
            reopened = screenshot(qmp, root / "trash-files-reopened.ppm")
            assert pixel(reopened, 1000, 230) == trash_row, "Files must be visible before Trash input"
            terminal_keys(qmp, "t")
            guest.until("Move selected item to Trash?", timeout=120)
            terminal_keys(qmp, "esc")
            terminal_keys(qmp, "t")
            guest.until("Move selected item to Trash?", timeout=120)
            terminal_keys(qmp, "ret")
            moved = guest.until("Moved to Trash and flushed.", timeout=120)
            identity = re.search(
                r"trash: metadata durable t[0-9a-f]{24} node=(\d+) source=/data/work/note.txt",
                moved)
            assert identity, moved
            trash_node = int(identity[1])
            terminal_keys(qmp, "g")
            guest.until("Trash: U restores", timeout=120)
            guest.until("minikwm: repaint complete", timeout=120)
            in_trash = screenshot(qmp, root / "desktop-real-trash.ppm")
            assert pixel(in_trash, 1000, 230) == trash_row, "Trash row must reach the visible desktop"
            terminal_keys(qmp, "u")
            guest.until("Restored and flushed without overwriting", timeout=120)
            guest.until("minikwm: repaint complete", timeout=120)
            terminal_keys(qmp, "slash")
            for value in "/data/work":
                terminal_keys(qmp, "slash" if value == "/" else value)
            terminal_keys(qmp, "ret")
            guest.until("minikwm: repaint complete", timeout=120)
            screenshot(qmp, root / "desktop-trash-restored.ppm")
        open_grid(1, existing=True)
        point(70, 238)
        click()
        point(370, 308)
        click()
        guest.until("Preferences saved and flushed", timeout=120)
        guest.until("minikwm: repaint complete", timeout=120)
        open_grid(2)
        text(qmp, f"http://10.0.2.2:{server.port}/start")
        key(qmp, "ret")
        guest.until("browser: state HTTP=200", timeout=120)
        guest.until("minikwm: repaint complete", timeout=120)
        screenshot(qmp, root / "browser-real-http.ppm")
        open_grid(3)
        key(qmp, "p")
        paused = guest.until("video: state=Paused", timeout=120)
        paused += guest.until("minikwm: repaint complete", timeout=120)
        samples = re.findall(r"at=(\d+),(\d+) rgb=(\d+),(\d+),(\d+)", paused)[-3:]
        assert len(samples) == 3, paused
        image = screenshot(qmp, root / "video-real-frame.ppm")
        for sample in samples:
            x, y, r, g, b = map(int, sample)
            assert pixel(image, x, y) == (r, g, b), (x, y, pixel(image, x, y), (r, g, b))
        open_grid(4)
        key(qmp, "ret")
        revealed = guest.until("game=mines safe=", timeout=120) + guest.until("\n", timeout=120)
        assert int(re.search(r"safe=(\d+)", revealed)[1]) > 0, revealed
        screenshot(qmp, root / "mines-revealed.ppm")
        open_grid(5)
        key(qmp, "spc")
        for _ in range(4):
            dropped = guest.until("game=tetris ", timeout=120) + guest.until("\n", timeout=120)
            if int(re.search(r"score=(\d+)", dropped)[1]) > 0:
                break
        else:
            raise AssertionError(dropped)
        screenshot(qmp, root / "tetris-hard-drop.ppm")
        open_grid(6)
        if args.menus:
            menu_execute(2)
        else:
            key(qmp, "c")
            guest.until("minikwm: repaint complete", timeout=120)
        screenshot(qmp, root / "mail-unsent-compose.ppm")
        key(qmp, "esc")
        open_grid(7)
        for value in "echo launcher-shell-ok":
            terminal_keys(qmp, "spc" if value == " " else "minus" if value == "-" else value)
        terminal_keys(qmp, "ret")
        guest.until("minik> ", timeout=120)
        guest.until("minikwm: repaint complete", timeout=120)
        shell = screenshot(qmp, root / "terminal-real-shell.ppm")
        rows = framebuffer_rows(shell, "launcher-shell-ok", native_font(16 * args.scale),
                                scale=args.scale)
        assert rows, "actual shell output must reach native terminal glyphs"
        (root / "terminal-real-shell.json").write_text(json.dumps(
            {"output": "launcher-shell-ok", "native_glyph_rows": rows, "scale": args.scale}))
        for value in "exit":
            terminal_keys(qmp, value)
        terminal_keys(qmp, "ret")
        guest.until("terminal: shell exited status=0", timeout=120)
        # Actual dock reopens an exited terminal as a new shell, rather than a decorative window.
        point(DOCK_X + 44 + DOCK.index("Terminal") * 76, 708)
        click()
        guest.until("applications: opened Terminal existing=false", timeout=120)
        guest.until("minikwm: repaint complete", timeout=120)
        # Other clients retain their real models and browser history.
        open_grid(2, existing=True)
        assert server.requests == ["/start","/dir/home"], server.requests
        for index,name in enumerate(DOCK[1:],start=1):
            point(DOCK_X+44+index*76,708)
            click()
            guest.until(f"applications: opened {name} existing=true",timeout=120)
            guest.until("minikwm: repaint complete",timeout=120)
            screenshot(qmp,root/f"dock-{name.lower()}.ppm")
        point(DOCK_X+44,708)
        guest.until(f"minikwm: cursor={DOCK_X+44},708",timeout=120)
        click()
        guest.until("applications: menu=true",timeout=120)
        guest.until("minikwm: repaint complete",timeout=120)
        apps_grid=screenshot(qmp,root/"dock-applications-grid.ppm")
        assert pixel(apps_grid,646,300)==(60,82,96),pixel(apps_grid,646,300)
        point(557,444)
        click()
        guest.until("applications: opened Tetris existing=true",timeout=120)
        guest.until("minikwm: repaint complete",timeout=120)
        open_grid(4, existing=True)
        point(120, 116)
        click()
        guest.until("applications: closed Minesweeper (state retained)", timeout=120)
        open_grid(4, existing=True)
        screenshot(qmp, root / "mines-close-reopen.ppm")
        if args.menus:
            point(35, 20)
            click()
            guest.until("menu: open=Some(0)", timeout=120)
            guest.until("minikwm: repaint complete", timeout=120)
            system = screenshot(qmp, root / "menu-system.ppm")
            assert pixel(system, 24, 62) == (83, 125, 232), pixel(system, 24, 62)
            key(qmp, "right")
            key(qmp, "right")
            guest.until("menu: open=Some(2)", timeout=120)
            guest.until("minikwm: repaint complete", timeout=120)
            key(qmp, "ret")
            guest.until("menu: hidden=true app=Minesweeper", timeout=120)
            guest.until("minikwm: repaint complete", timeout=120)
            screenshot(qmp, root / "menu-close-keeps-state.ppm")
            open_grid(4, existing=True)
            key(qmp, "f2")
            guest.until("menu: open=Some(0)", timeout=120)
            guest.until("minikwm: repaint complete", timeout=120)
            for _ in range(4):
                key(qmp, "right")
            guest.until("menu: open=Some(4)", timeout=120)
            guest.until("minikwm: repaint complete", timeout=120)
            key(qmp, "ret")
            guest.until("menu: zoom=16,48 1248x656", timeout=120)
            guest.until("minikwm: repaint complete", timeout=120)
            zoomed = screenshot(qmp, root / "menu-actual-window-zoom.ppm")
            assert pixel(zoomed, 100, 60) == (54, 55, 64), pixel(zoomed, 100, 60)
            key(qmp, "f11")
            guest.until("minikwm: focus=2 window=0,0", timeout=120)
            guest.until("minikwm: repaint complete", timeout=120)
            # A popup outside-click is consumed, not sent to the underlying client.
            key(qmp, "f2")
            guest.until("menu: open=Some(0)", timeout=120)
            guest.until("minikwm: repaint complete", timeout=120)
            restored = screenshot(qmp, root / "menu-restores-fullscreen.ppm")
            assert pixel(restored, 600, 20) == (32, 33, 39), pixel(restored, 600, 20)
            old_pointer = tuple(position)
            point(300, 320)
            click()
            guest.until("menu: open=None app=Minesweeper", timeout=120)
            guest.until("minikwm: repaint complete", timeout=120)
            dismissed = screenshot(qmp, root / "menu-outside-click-dismiss.ppm")
            # Compare the actual lower game board, excluding only old/new cursors.
            for y in range(220, 430):
                for x in range(25, 310):
                    if any(px <= x < px + 20 and py <= y < py + 24
                           for px, py in (old_pointer, (300, 320))):
                        continue
                    assert pixel(restored, x, y) == pixel(dismissed, x, y), \
                        ("popup click changed underlying game", x, y)
            for cancel in (True, False):
                key(qmp, "f2")
                guest.until("menu: open=Some(0)", timeout=120)
                guest.until("minikwm: repaint complete", timeout=120)
                key(qmp, "down")
                key(qmp, "down")
                key(qmp, "ret")
                guest.until("app=Minesweeper confirm=true", timeout=120)
                guest.until("minikwm: repaint complete", timeout=120)
                screenshot(qmp, root / f"menu-quit-confirm-{cancel}.ppm")
                if cancel:
                    key(qmp, "esc")
                    guest.until("menu: open=None app=Minesweeper", timeout=120)
                    guest.until("minikwm: repaint complete", timeout=120)
                else:
                    key(qmp, "down")
                    key(qmp, "ret")
        else:
            key(qmp, "f10")
        stopped = guest.until("minik> ", timeout=120)
        contains(stopped, "display: released")
        contains(guest.command("cat /data/work/copied.txt"), note.read_text().strip())
        if args.trash:
            contains(guest.command("cat /data/work/note.txt"), note.read_text().strip())
            stat = guest.command("control stat /data/work/note.txt")
            assert int(re.search(r"node=(\d+)", stat)[1]) == trash_node, stat
        contains(guest.command("cat /data/desktop.prefs"), "MDP1")
        assert free_pages(guest.command("mem")) == baseline
        guest.halt()
        boot_disk=root/"desktop-launcher-boot.img"
        upgrade(disk,boot_disk,version=4,additions=[f"/data/desktop-startup={startup}"])
        result = {"cpus": args.cpus, "physical": [1280 * args.scale, 800 * args.scale], "scale": args.scale, "opened": opened,
            "grid": "real native 4x2 icon grid and keyboard navigation",
            "dock": ", ".join(DOCK) + "; real terminal restart and retained games/mail",
            "functional": "native file copy, persisted Settings, own-engine HTTP, real MPEG RGB pixels, Mines reveal, Tetris hard-drop, unsent Mail, real shell",
            "lifecycle": "single Display lease; model retention, close/reopen and exact free-page reclamation",
            "audio": "unsupported; NASA fixture has no audio",
            "menus": args.menus,
            "widgets": args.widgets,
            "trash": args.trash, "trash_source_node": trash_node,
            "launch": launch, "startup": "/data/desktop-startup", "stopped_disk": str(boot_disk),
            "iso": str(args.iso.resolve()), "binary_bytes": binary.stat().st_size}
        (root / "proof.json").write_text(json.dumps(result, indent=2) + "\n")
        print(f"PASS native launcher {result}\nEvidence: {root}")
    finally:
        if qmp:
            qmp.socket.close()
        (root / "guest.log").write_bytes(guest.transcript)
        guest.close()
        server.close()


if __name__ == "__main__":
    main()
