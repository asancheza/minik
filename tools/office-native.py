#!/usr/bin/env python3
"""Input-driven Office proof on exclusively owned QEMU disks, never UTM disks."""
import argparse
import hashlib
import json
from pathlib import Path
import runpy
import re
import tempfile
import time
import struct

from smoke import Minik, ROOT, free_pages
from minikwm import Monitor, move, mouse, pixel, provision, screenshot, send, upgrade

keys = runpy.run_path(str(ROOT / "tools/graphical-terminal.py"))["keys"]
read_for = runpy.run_path(str(ROOT / "tools/boot-choice.py"))["read_for"]
native_font = runpy.run_path(str(ROOT / "tools/graphical-terminal.py"))["native_font"]


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def boot(guest, socket):
    monitor = Monitor(socket)
    guest.until("minik> ", timeout=120)
    return monitor


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", type=Path, required=True)
    parser.add_argument("--host", type=Path, required=True)
    parser.add_argument("--client", type=Path, required=True)
    parser.add_argument("--evidence", type=Path, required=True)
    parser.add_argument("--cpus", type=int, choices=(2, 4), default=2)
    parser.add_argument("--scale", type=int, choices=(1, 2), default=1)
    parser.add_argument("--format", type=int, choices=(4, 5), default=4)
    parser.add_argument("--extended", action="store_true")
    parser.add_argument("--source-revision")
    args = parser.parse_args()
    if args.source_revision and re.fullmatch("[0-9a-f]{40}", args.source_revision) is None:
        parser.error("--source-revision must be the actual full source commit SHA")
    args.evidence.mkdir(parents=True, exist_ok=True)
    root = Path(tempfile.mkdtemp(prefix=f"office-{args.scale}-{args.cpus}-", dir=args.evidence)).resolve()
    blank, disk = root / "blank.img", root / "office.img"
    provision(blank)
    qemu_args = ("-vga", "std", "-global", "VGA.vgamem_mb=32")
    assert args.host.stat().st_size <= 2 * 1024 * 1024
    assert args.client.stat().st_size <= 1048576
    guest = Minik(iso=args.iso, disk=blank, network=False, cpus=args.cpus, qmp=root / "format.sock", qemu_args=qemu_args)
    monitor = None
    try:
        monitor = boot(guest, root / "format.sock")
        guest.halt()
    finally:
        if monitor:
            monitor.close()
        (root / "format.log").write_bytes(guest.transcript)
        guest.close()
    additions = [
        f"/data/minikwm={args.host.resolve()}", f"/data/office={args.client.resolve()}",
        f"/data/mono-large.bin={ROOT / 'apps/assets/mono-large.bin'}",
        f"/data/inter-gray-32.bin={ROOT / 'apps/assets/inter-gray-32.bin'}",
    ]
    if args.extended:
        for name, content in [
            ("input.csv", b'001,"a,b","line\nbreak","=1+1"\r\n'),
            ("utf8.txt", "café\n東京".encode()),
            ("bad.mdoc", b"NOT-A-DOCUMENT"),
            ("big.txt", b"a" * 4097),
            ("bad.csv", b'"unclosed'),
            ("report.txt", b"Quarterly report\nMinik Office native suite\nOverview\n"
             b"Revenue grew from 120 to 150 this quarter.\n"
             b"The team shipped the new editor and spreadsheet.\n"
             b"Next steps\nReview the budget\nPrepare the next release\n"),
        ]:
            fixture = root / name
            fixture.write_bytes(content)
            additions.append(f"/data/{name}={fixture}")
        legacy_text = b"legacy"
        header = b"MDOC" + struct.pack("<HHI", 1, 0, len(legacy_text))
        payload = legacy_text + bytes(len(legacy_text))
        checksum = 0x811c9dc5
        for byte in header + payload:
            checksum = ((checksum ^ byte) * 0x01000193) & 0xffffffff
        legacy = root / "legacy.mdoc"
        legacy.write_bytes(header + struct.pack("<I", checksum) + payload)
        additions.append(f"/data/legacy.mdoc={legacy}")
    upgrade(blank, disk, version=args.format, additions=additions)
    results = {"cpus": args.cpus, "scale": args.scale, "ram_mib": 128,
               "disk_format": args.format,
               "iso_sha256": digest(args.iso), "host_sha256": digest(args.host),
               "client_sha256": digest(args.client), "client_bytes": args.client.stat().st_size,
               "harness_sha256": digest(Path(__file__)),
               "source_revision": args.source_revision,
               "host_dependency_revision": "1bd195afdfe71103cceae06c9419e59f5c680c1b",
               "host_launcher_sha256": digest(ROOT / "apps/src/bin/minikwm/external.rs"),
               "host_launch": "production --gui office registry entry",
               "source_sha256": {str(path.relative_to(ROOT)): digest(path) for path in
                                [*sorted((ROOT / "apps/src").glob("office_*.rs")), ROOT / "apps/src/bin/office.rs",
                                 ROOT / "apps/src/calculator_ui.rs", ROOT / "packages/gui/src/lib.rs",
                                 ROOT / "packages/gui/src/client.rs"]}}
    for reboot in range(2):
        socket = root / f"boot{reboot}.sock"
        guest = Minik(iso=args.iso, disk=disk, network=False, cpus=args.cpus, qmp=socket, qemu_args=qemu_args)
        monitor = None
        position = [640, 400]
        try:
            monitor = boot(guest, socket)
            baseline = free_pages(guest.command("mem"))
            launch = f"/data/minikwm --gui office --trace --scale {args.scale} --desktop-profile"
            send(guest, launch)
            guest.until("office: module=Docs", timeout=120)
            guest.until("minikwm: repaint complete", timeout=120)

            def click(x, y):
                # Office launch window (160,60,982,681); client is 980x640.
                target = [161 + x, 100 + y]
                move(monitor, (target[0] - position[0]) * args.scale, (target[1] - position[1]) * args.scale)
                position[:] = target
                mouse(monitor, button=True)
                mouse(monitor, button=False)

            def wait(status):
                line = guest.until(f"status={status}", timeout=120)
                return line + guest.until("minikwm: repaint complete", timeout=120)

            def chrome():
                target = [176, 78]
                move(monitor, (target[0] - position[0]) * args.scale, (target[1] - position[1]) * args.scale)
                position[:] = target
                mouse(monitor, button=True)
                mouse(monitor, button=False)

            def resize(y, dy):
                target = [1139, y]
                move(monitor, (target[0] - position[0]) * args.scale, (target[1] - position[1]) * args.scale)
                position[:] = target
                mouse(monitor, button=True)
                move(monitor, 0, dy * args.scale)
                position[1] += dy
                mouse(monitor, button=False)

            def type_text(value):
                for index, char in enumerate(value):
                    if char in "/.":
                        keys(monitor, "slash" if char == "/" else "dot")
                    else:
                        keys(monitor, char)
                    guest.until(f"path={value[:index + 1]} status=", timeout=120)
                    guest.until("minikwm: repaint complete", timeout=120)

            def path(value):
                click(60, 12)
                type_text(value)
                keys(monitor, "ret")

            def cell(value, expected):
                mapping = {"/": "slash", ".": "dot", "=": "equal", "(": ("shift", "9"),
                           ")": ("shift", "0"), ":": ("shift", "semicolon")}
                for index, char in enumerate(value):
                    code = mapping.get(char, ("shift", char.lower()) if char.isupper() else char)
                    keys(monitor, *(code if isinstance(code, tuple) else (code,)))
                    guest.until(f"edit={value[:index + 1]} path=", timeout=120)
                    guest.until("minikwm: repaint complete", timeout=120)
                keys(monitor, "ret")
                guest.until(f"value={expected}", timeout=120)
                guest.until(" edit=", timeout=120)
                guest.until("minikwm: repaint complete", timeout=120)

            def sheet_pixels(name):
                font = native_font(12 * args.scale)
                advance = 8 * args.scale
                for attempt in range(8):
                    image = screenshot(monitor, root / name)
                    assert image[:2] == (1280 * args.scale, 800 * args.scale)
                    mismatch = None
                    for column, char in enumerate("12"):
                        for y, row in enumerate(font[char]):
                            for x, alpha in enumerate(row):
                                expected = tuple((255 * (255 - alpha) + 31 * alpha + 127) // 255
                                                 for _ in range(3))
                                actual = pixel(image, (161 + 247) * args.scale + column * advance + x,
                                               (100 + 141) * args.scale + y)
                                if actual != expected:
                                    mismatch = (column, x, y, actual, expected)
                                    break
                            if mismatch:
                                break
                        if mismatch:
                            break
                    if mismatch is None:
                        return
                    time.sleep(0.1)
                raise AssertionError(("actual spreadsheet glyph pixels", mismatch))

            def text_pixels(name, text, x, y, size, foreground, background=(242,242,242)):
                font = native_font(size * args.scale)
                advance = (size * 3 + 4) // 5 * args.scale
                for attempt in range(8):
                    image = screenshot(monitor, root / name)
                    mismatch = None
                    for column, char in enumerate(text):
                        for gy, row in enumerate(font[char]):
                            for gx, alpha in enumerate(row):
                                expected = tuple((bg * (255 - alpha) + fg * alpha + 127) // 255
                                                 for bg, fg in zip(background, foreground))
                                actual = pixel(image, (161 + x) * args.scale + column * advance + gx,
                                               (100 + y) * args.scale + gy)
                                if actual != expected:
                                    mismatch = (column, gx, gy, actual, expected)
                                    break
                            if mismatch:
                                break
                        if mismatch:
                            break
                    if mismatch is None:
                        return
                    time.sleep(0.1)
                raise AssertionError(("actual Office text pixels", text, mismatch))

            def go_to(address):
                keys(monitor, "ctrl", "g")
                wait("Go to cell; enter A1 through P32")
                for char in address.lower():
                    keys(monitor, char)
                keys(monitor, "ret")
                return wait("Cell selected")

            if reboot == 0:
                for code in ["h", "e", "l", "l", "o"]:
                    keys(monitor, code)
                guest.until("doc_bytes=5", timeout=120)
                keys(monitor, "ctrl", "a")
                click(298, 85)
                keys(monitor, "ctrl", "z")
                keys(monitor, "ctrl", "y")
                click(145, 40)
                wait("Saved native file")
                screenshot(monitor, root / "01-docs-saved.ppm")
                if args.extended:
                    text_pixels("00b-docs-word-count.ppm", "1 words | 5 chars | 1 paragraphs",
                                8, 624, 8, (95,99,104))
                    keys(monitor, "ctrl", "b")
                    line = wait("Bold toggled")
                    assert "dirty=true" in line and "bold=false" in line, line
                    keys(monitor, "ctrl", "z")
                    guest.until("dirty=false doc_bytes=5", timeout=120)
                    guest.until("minikwm: repaint complete", timeout=120)
                    keys(monitor, "ctrl", "l")
                    wait("List toggled")
                    text_pixels("00c-docs-list-shortcut.ppm", "-", 122, 176, 16, (45,48,56), (255,255,255))
                    keys(monitor, "ctrl", "z")
                    guest.until("dirty=false doc_bytes=5", timeout=120)
                    guest.until("minikwm: repaint complete", timeout=120)
                    keys(monitor, "home")
                    keys(monitor, "delete")
                    guest.until("doc_bytes=4", timeout=120)
                    keys(monitor, "ctrl", "z")
                    guest.until("dirty=false doc_bytes=5", timeout=120)
                    guest.until("minikwm: repaint complete", timeout=120)
                    keys(monitor, "end")
                    results["native_docs_shortcuts_and_word_count"] = True
                    keys(monitor, "ctrl", "f")
                    for char in "ell":
                        keys(monitor, char)
                    keys(monitor, "ret")
                    line = wait("Match selected")
                    assert "doc_bytes=5" in line and "dirty=false" in line, line
                    for attempt in range(8):
                        image = screenshot(monitor, root / "00a-docs-find.ppm")
                        outside = pixel(image, (161 + 123) * args.scale, (100 + 204) * args.scale)
                        selected = pixel(image, (161 + 133) * args.scale, (100 + 204) * args.scale)
                        if outside == (255,255,255) and selected == (181,213,255):
                            break
                        time.sleep(0.1)
                    else:
                        raise AssertionError(("native find selected match", outside, selected))
                    results["native_find_selected_match"] = True
                    keys(monitor, "ctrl", "a")
                    keys(monitor, "right")
                    keys(monitor, "x")
                    guest.until("doc_bytes=6", timeout=120)
                    guest.until("minikwm: repaint complete", timeout=120)
                    resize(738, -400)
                    keys(monitor, "q")
                    line = wait("Resize the window to edit")
                    assert "doc_bytes=6" in line and "dirty=true" in line, line
                    chrome()
                    guest.until("office: close decision Wait", timeout=120)
                    screenshot(monitor, root / "01a-small-close-confirm.ppm")
                    keys(monitor, "n")
                    guest.until("office: close decision Cancel", timeout=120)
                    resize(338, 400)
                    keys(monitor, "ctrl", "z")
                    line = guest.until("doc_bytes=5", timeout=120)
                    assert "dirty=false" in line, line
                    guest.until("minikwm: repaint complete", timeout=120)
                    results["small_resize_retained_draft_and_close_guard"] = True
                    path("/data/legacy.mdoc")
                    click(82, 40)
                    line = wait("Opened native file")
                    assert "doc_bytes=6" in line, line
                    path("/data/report.txt")
                    click(205, 40)
                    line = wait("Imported text")
                    report_bytes = (root / "report.txt").stat().st_size
                    assert int(re.findall(r"doc_bytes=(\d+)", line)[-1]) == report_bytes, line
                    click(122, 180)
                    keys(monitor, "home")
                    keys(monitor, "shift", "end")
                    click(190, 85)
                    keys(monitor, "ctrl", "b")
                    wait("Bold toggled")
                    keys(monitor, "ctrl", "u")
                    wait("Underline toggled")
                    click(432, 85)
                    keys(monitor, "right")
                    click(122, 176 + 6 * 40 + 5)
                    keys(monitor, "home")
                    keys(monitor, "shift", "down")
                    keys(monitor, "shift", "end")
                    click(610, 85)
                    keys(monitor, "ctrl", "c")
                    wait("Text and styles copied internally")
                    keys(monitor, "ctrl", "x")
                    wait("Text cut internally")
                    keys(monitor, "ctrl", "z")
                    guest.until(f"doc_bytes={report_bytes}", timeout=120)
                    guest.until("minikwm: repaint complete", timeout=120)
                    keys(monitor, "right")
                    keys(monitor, "ret")
                    keys(monitor, "ctrl", "v")
                    wait("Styled text pasted")
                    keys(monitor, "ctrl", "z")
                    keys(monitor, "ctrl", "z")
                    keys(monitor, "ctrl", "r")
                    wait("Replace: enter search text")
                    for char in "budget":
                        keys(monitor, char)
                    keys(monitor, "ret")
                    wait("Replace: enter replacement")
                    for char in "plan":
                        keys(monitor, char)
                    keys(monitor, "ret")
                    wait("Replaced all matches")
                    path("/data/report.mdoc")
                    click(145, 40)
                    wait("Saved native file")
                    screenshot(monitor, root / "01b-rich-document.ppm")
                    click(82, 40)
                    wait("Opened native file")
                    screenshot(monitor, root / "01c-rich-document-reopened.ppm")
                    path("/data/document.mdoc")
                    click(82, 40)
                    wait("Opened native file")
                    results["native_styled_clipboard_replace_legacy_and_reopen"] = True
                click(20, 12)
                guest.until("module=Sheets", timeout=120)
                for code in ["1", "0", "ret", "right", "equal", "shift-a", "1", "shift-equal", "2", "ret"]:
                    if code == "shift-a":
                        keys(monitor, "shift", "a")
                    elif code == "shift-equal":
                        keys(monitor, "shift", "equal")
                    else:
                        keys(monitor, code)
                guest.until("value=12", timeout=120)
                click(145, 40)
                wait("Saved native file")
                sheet_pixels("02-sheets-formula.ppm")
                if args.extended:
                    line = go_to("P32")
                    assert "row=31 col=15" in line, line
                    keys(monitor, "home")
                    guest.until("row=31 col=0", timeout=120)
                    keys(monitor, "pgup")
                    guest.until("row=13 col=0", timeout=120)
                    keys(monitor, "pgdn")
                    guest.until("row=31 col=0", timeout=120)
                    keys(monitor, "end")
                    guest.until("row=31 col=15", timeout=120)
                    keys(monitor, "ctrl", "g")
                    wait("Go to cell; enter A1 through P32")
                    keys(monitor, "q")
                    keys(monitor, "1")
                    keys(monitor, "ret")
                    line = wait("Invalid cell address")
                    assert "row=31 col=15" in line, line
                    keys(monitor, "esc")
                    line = go_to("E1")
                    assert "row=0 col=4" in line, line
                    keys(monitor, "7")
                    guest.until("edit=7 path=", timeout=120)
                    keys(monitor, "tab")
                    guest.until("row=0 col=5", timeout=120)
                    keys(monitor, "shift", "tab")
                    guest.until("row=0 col=4 value=7", timeout=120)
                    keys(monitor, "ret")
                    guest.until("edit=7 path=", timeout=120)
                    keys(monitor, "ctrl", "a")
                    for index in range(10):
                        keys(monitor, "9")
                        guest.until(f"edit={'9' * (index + 1)} path=", timeout=120)
                        guest.until("minikwm: repaint complete", timeout=120)
                    keys(monitor, "tab")
                    line = wait("Cell rejected")
                    assert "row=0 col=4 value=7 edit=9999999999" in line, line
                    screenshot(monitor, root / "02d-invalid-tab-retained.ppm")
                    keys(monitor, "esc")
                    go_to("A2")
                    for x, function in [(408, "SUM"), (488, "AVERAGE"), (598, "MIN"), (668, "MAX")]:
                        click(x, 40)
                        line = wait("Column range prepared")
                        assert f"edit=={function}(A1:A1)" in line, line
                        keys(monitor, "ret")
                        line = wait("Cell updated; formulas recalculated")
                        assert "row=1 col=0 value=10" in line, line
                    screenshot(monitor, root / "02c-sheets-function-buttons.ppm")
                    keys(monitor, "ret")
                    guest.until("edit==MAX(A1:A1) path=", timeout=120)
                    click(408, 40)
                    line = wait("Finish or cancel current cell")
                    assert "edit==MAX(A1:A1)" in line and "value=10" in line, line
                    keys(monitor, "esc")
                    results["native_invalid_tab_and_formula_edit_retained"] = True
                    line = go_to("B1")
                    assert "value=12" in line, line
                    results["native_address_navigation_tab_and_function_buttons"] = True
                    go_to("A1")
                    keys(monitor, "shift", "down")
                    keys(monitor, "shift", "right")
                    keys(monitor, "ctrl", "c")
                    wait("Range copied internally")
                    go_to("D4")
                    keys(monitor, "ctrl", "v")
                    line = wait("Range pasted")
                    assert "row=3 col=3 value=10" in line, line
                    screenshot(monitor, root / "02e-range-copy-paste.ppm")
                    keys(monitor, "ctrl", "z")
                    line = wait("Undo applied")
                    assert "row=3 col=3 value= edit=" in line, line
                    keys(monitor, "ctrl", "y")
                    line = wait("Redo applied")
                    assert "row=3 col=3 value=10" in line, line
                    keys(monitor, "ctrl", "x")
                    line = wait("Range cut")
                    assert "row=3 col=3 value= edit=" in line, line
                    keys(monitor, "ctrl", "z")
                    line = wait("Undo applied")
                    assert "row=3 col=3 value=10" in line, line
                    keys(monitor, "delete")
                    wait("Range cleared")
                    keys(monitor, "ctrl", "z")
                    line = wait("Undo applied")
                    assert "row=3 col=3 value=10" in line, line
                    screenshot(monitor, root / "02g-range-clear-undone.ppm")
                    click(408, 40)
                    line = wait("Selected range prepared")
                    assert "edit==SUM(D4:E5)" in line, line
                    keys(monitor, "ret")
                    line = wait("Cell updated; formulas recalculated")
                    assert "row=5 col=3 value=32" in line, line
                    screenshot(monitor, root / "02f-range-function.ppm")
                    go_to("A1")
                    keys(monitor, "ctrl", "a")
                    wait("Whole sheet selected")
                    keys(monitor, "ctrl", "c")
                    wait("Range exceeds 64 cells")
                    go_to("B1")
                    results["native_rectangular_copy_paste_clear_group_undo_and_function"] = True
                    keys(monitor, "right")
                    cell("=SUM(A1:B1)", "22")
                    keys(monitor, "left")
                    keys(monitor, "left")
                    cell("20", "20")
                    keys(monitor, "right")
                    guest.until("value=22", timeout=120)
                    keys(monitor, "right")
                    guest.until("value=42", timeout=120)
                    keys(monitor, "left")
                    keys(monitor, "left")
                    cell("10", "10")
                    keys(monitor, "right")
                    guest.until("value=12", timeout=120)
                    keys(monitor, "right")
                    guest.until("value=22", timeout=120)
                    keys(monitor, "ctrl", "c")
                    keys(monitor, "down")
                    keys(monitor, "ctrl", "v")
                    guest.until("value=22", timeout=120)
                    keys(monitor, "ret")
                    guest.until("edit==SUM(A1:B1) path=", timeout=120)
                    keys(monitor, "esc")
                    cell("=1/0", "#DIV/0")
                    keys(monitor, "right")
                    cell("=D2", "#CYCLE")
                    screenshot(monitor, root / "02a-range-cycle-errors.ppm")
                    keys(monitor, "up")
                    keys(monitor, "left")
                    keys(monitor, "left")
                    click(145, 40)
                    wait("Saved native file")
                    click(270, 40)
                    wait("Exported new TXT/CSV")
                    path("/data/input.csv")
                    click(205, 40)
                    line = wait("Imported text")
                    assert "value=001" in line, line
                    path("/data/imported.msheet")
                    click(145, 40)
                    wait("Saved native file")
                    keys(monitor, "ret")
                    keys(monitor, "ret")
                    line = wait("Cell unchanged")
                    assert "value=001" in line and "dirty=false" in line, line
                    click(270, 40)
                    wait("Exported new TXT/CSV")
                    path("/data/bad.csv")
                    click(205, 40)
                    line = wait("Error: malformed or oversized TXT/CSV")
                    assert "value=001" in line, line
                    path("/data/workbook.msheet")
                    click(82, 40)
                    wait("Opened native file")
                    keys(monitor, "right")
                    guest.until("value=12", timeout=120)
                click(20, 12)
                if args.extended:
                    path("/data/utf8.txt")
                    click(205, 40)
                    wait("Imported text")
                    path("/data/unicode.mdoc")
                    click(145, 40)
                    wait("Saved native file")
                    click(270, 40)
                    wait("Exported new TXT/CSV")
                    screenshot(monitor, root / "02b-unicode-preserved.ppm")
                    path("/data/document.mdoc")
                    click(82, 40)
                    wait("Opened native file")
                    path("/data/bad.mdoc")
                    click(82, 40)
                    line = wait("Error: native file corrupt")
                    assert "doc_bytes=5" in line, line
                    path("/data/big.txt")
                    click(205, 40)
                    line = wait("Error: malformed or oversized TXT/CSV")
                    assert "doc_bytes=5" in line, line
                    path("/data/document.mdoc")
                keys(monitor, "right")
                keys(monitor, "x")
                click(5, 40)
                screenshot(monitor, root / "03-unsaved-confirm.ppm")
                click(520, 366)
                chrome()
                guest.until("office: close decision Wait", timeout=120)
                read_for(guest, 4)
                assert "office: close guard acknowledged/alive" in guest.transcript.decode()
                image = screenshot(monitor, root / "03b-chrome-close-confirm.ppm")
                assert pixel(image, (161 + 260) * args.scale, (100 + 320) * args.scale) == (242,242,242)
                assert pixel(image, (161 + 606) * args.scale, (100 + 360) * args.scale) == (0,122,255)
                assert pixel(image, (161 + 700) * args.scale, (100 + 80) * args.scale) == (236,236,238)
                click(520, 366)
                guest.until("office: close decision Cancel", timeout=120)
                results["native_macos_confirmation_mouse_cancel"] = True
                click(145, 40)
                wait("Saved native file")
                keys(monitor, "q")
                keys(monitor, "f10")
                guest.until("office: close decision Wait", timeout=120)
                keys(monitor, "n")
                guest.until("office: close decision Cancel", timeout=120)
                click(940, 12)
                keys(monitor, "y")
            else:
                click(82, 40)
                line = wait("Opened native file")
                assert "doc_bytes=6" in line, line
                screenshot(monitor, root / "04-docs-reboot.ppm")
                if args.extended:
                    path("/data/report.mdoc")
                    click(82, 40)
                    wait("Opened native file")
                    for attempt in range(8):
                        image = screenshot(monitor, root / "04a-rich-document-reboot.ppm")
                        underline = pixel(image, (161 + 126) * args.scale, (100 + 207) * args.scale)
                        if underline == (20,93,190):
                            break
                        time.sleep(0.1)
                    else:
                        raise AssertionError(("reopened blue underline", underline))
                    path("/data/document.mdoc")
                    click(82, 40)
                    wait("Opened native file")
                    results["native_rich_document_survived_reboot"] = True
                click(20, 12)
                click(82, 40)
                wait("Opened native file")
                screenshot(monitor, root / "05-sheets-reboot.ppm")
                if args.extended:
                    keys(monitor, "right")
                    guest.until("value=12", timeout=120)
                    keys(monitor, "ret")
                    guest.until("edit==A1+2 path=", timeout=120)
                    keys(monitor, "esc")
                    keys(monitor, "right")
                    guest.until("value=22", timeout=120)
                    keys(monitor, "ret")
                    guest.until("edit==SUM(A1:B1) path=", timeout=120)
                    keys(monitor, "esc")
                    keys(monitor, "down")
                    guest.until("value=#DIV/0", timeout=120)
                    keys(monitor, "right")
                    guest.until("value=#CYCLE", timeout=120)
                    line = go_to("D4")
                    assert "value=10" in line, line
                    line = go_to("E4")
                    assert "value=12" in line, line
                    keys(monitor, "ret")
                    guest.until("edit==A1+2 path=", timeout=120)
                    keys(monitor, "esc")
                    line = go_to("D6")
                    assert "value=32" in line, line
                    keys(monitor, "ret")
                    guest.until("edit==SUM(D4:E5) path=", timeout=120)
                    keys(monitor, "esc")
                    screenshot(monitor, root / "05a-range-reboot.ppm")
                    results["native_copied_range_and_formula_survived_reboot"] = True
                    path("/data/imported.msheet")
                    click(82, 40)
                    line = wait("Opened native file")
                    assert "value=001" in line, line
                    for _ in range(3):
                        keys(monitor, "right")
                    guest.until("value==1+1", timeout=120)
                    keys(monitor, "ret")
                    keys(monitor, "ret")
                    line = wait("Cell unchanged")
                    assert "value==1+1" in line and "dirty=false" in line, line
            # Clean host close, then desktop exit. Each boot gets its own baseline.
            if reboot != 0:
                chrome()
            guest.until("status=0 closing=true", timeout=120)
            keys(monitor, "esc")
            guest.until("minik> ", timeout=120)
            after = free_pages(guest.command("mem"))
            assert after == baseline, (baseline, after)
            results[f"boot{reboot}_free_pages"] = {"before": baseline, "after": after}
            if args.extended:
                exported = guest.command("cat /data/unicode.txt")
                # Minik cat explicitly escapes non-ASCII bytes on the serial terminal.
                expected = "".join(chr(byte) if byte < 128 else f"\\x{byte:02x}"
                                   for byte in "café\n東京".encode())
                assert expected in exported, exported
                exported = guest.command("cat /data/imported.csv")
                assert "001" in exported and '"a,b"' in exported and "=1+1" in exported, exported
            guest.halt()
        finally:
            if monitor:
                monitor.close()
            (root / f"boot{reboot}.log").write_bytes(guest.transcript)
            guest.close()
    if args.extended:
        before_disk = digest(disk)
        socket = root / "readonly.sock"
        guest = Minik(iso=args.iso, disk=disk, disk_options=",readonly=on", network=False,
                      cpus=args.cpus, qmp=socket, qemu_args=qemu_args)
        monitor = None
        position = [640, 400]
        try:
            monitor = boot(guest, socket)
            baseline = free_pages(guest.command("mem"))
            launch = f"/data/minikwm --gui office --trace --scale {args.scale} --desktop-profile"
            send(guest, launch)
            guest.until("office: module=Docs", timeout=120)
            guest.until("office: close guard acknowledged/alive", timeout=120)
            click(82, 40)
            line = wait("Opened native file")
            assert "doc_bytes=6" in line, line
            keys(monitor, "right")
            keys(monitor, "x")
            click(145, 40)
            line = wait("Error: read-only executable or filesystem")
            assert "dirty=true" in line, line
            screenshot(monitor, root / "06-readonly-error.ppm")
            chrome()
            guest.until("office: close decision Wait", timeout=120)
            keys(monitor, "y")
            guest.until("status=0 closing=true", timeout=120)
            keys(monitor, "f7")
            keys(monitor, "2")
            guest.until("office: module=Docs", timeout=120)
            click(82, 40)
            line = wait("Opened native file")
            assert "doc_bytes=6" in line, line
            chrome()
            guest.until("status=0 closing=true", timeout=120)
            keys(monitor, "esc")
            guest.until("minik> ", timeout=120)
            after = free_pages(guest.command("mem"))
            assert baseline == after
            results["readonly_free_pages"] = {"before": baseline, "after": after}
            guest.halt()
        finally:
            if monitor:
                monitor.close()
            (root / "readonly.log").write_bytes(guest.transcript)
            guest.close()
        assert before_disk == digest(disk), "read-only disk changed"
        results["readonly_disk_unchanged"] = True
    (root / "result.json").write_text(json.dumps(results, indent=2) + "\n")
    print(json.dumps({"evidence": str(root), **results}, indent=2))


if __name__ == "__main__":
    main()
