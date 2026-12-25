#!/usr/bin/env python3
"""Real graphical shell/PS2/editor proof using exclusively private guest disks."""
import argparse
import json
from pathlib import Path
import re
import subprocess
import tempfile
import time

from smoke import Minik, ROOT, contains, free_pages
from minikwm import Monitor, provision, upgrade, screenshot, send, move, mouse, pixel


def keys(qmp, *codes):
    qmp.command("send-key", {"keys": [{"type": "qcode", "data": code} for code in codes], "hold-time": 30})
    time.sleep(0.18)


def text(qmp, value):
    names = {" ": "spc", "\r": "ret", "\n": "ret", "/": "slash", "-": "minus",
             ".": "dot", ";": "semicolon", "'": "apostrophe", "=": "equal",
             "\\": "backslash"}
    shifted = {":": "semicolon", "_": "minus", '"': "apostrophe", ">": "dot", "|": "backslash",
               "(": "9", ")": "0"}
    for char in value:
        if char.isupper():
            keys(qmp, "shift", char.lower())
        elif char in shifted:
            keys(qmp, "shift", shifted[char])
        else:
            keys(qmp, names.get(char, char))


def command(guest, qmp, line, marker="minik> "):
    guest.pending.clear()
    text(qmp, line + "\r")
    return guest.until(marker, timeout=90)

def framebuffer_rows(image, needle, glyphs, left=74, top=214):
    matches = []
    for row in range(24):
        matched = True
        for col, char in enumerate(needle):
            for y, bits in enumerate(glyphs[char]):
                for x in range(5):
                    actual = pixel(image, left + col * 6 + x, top + row * 9 + y)
                    expected = (0xdc, 0xe6, 0xeb) if bits & (16 >> x) else (9, 27, 41)
                    matched &= actual == expected
        if matched:
            matches.append(row)
    return matches


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--evidence", type=Path, required=True)
    parser.add_argument("--cpus", type=int, choices=(2, 4), default=2)
    parser.add_argument("--nano", type=Path)
    parser.add_argument("--vim", type=Path)
    args = parser.parse_args()
    args.evidence.mkdir(parents=True, exist_ok=True)
    root = Path(tempfile.mkdtemp(prefix=f"terminal-{args.cpus}-", dir=args.evidence)).resolve()
    blank, disk = root / "blank.img", root / "terminal.img"
    provision(blank)
    guest = Minik(iso=args.iso, disk=blank, network=False, cpus=args.cpus)
    try:
        guest.until("minik> ", timeout=90)
        guest.halt()
    finally:
        (root / "format.log").write_bytes(guest.transcript)
        guest.close()
    additions = []
    binaries = [("minikwm", args.out / "minikwm"), ("terminal-probe", args.out / "examples/terminal-probe")]
    if args.nano:
        binaries.append(("nano", args.nano))
    if args.vim:
        binaries.append(("vim", args.vim))
    for name, binary in binaries:
        stripped = root / f"{name}.elf"
        subprocess.run(["x86_64-linux-gnu-objcopy", "--strip-all", binary, stripped], check=True)
        additions.append(f"/data/{name}={stripped}")
    note = root / "note.txt"
    note.write_text("alpha\nbeta\n")
    additions.append(f"/data/note.txt={note}")
    if args.vim:
        additions.append(f"/data/vim-note.txt={note}")
    scroll = root / "scroll.sh"
    scroll.write_text("".join(f"echo scroll-{i:02d}\n" for i in range(40)))
    additions.append(f"/data/scroll.sh={scroll}")
    upgrade(blank, disk, additions=additions)
    guest = Minik(iso=args.iso, disk=disk, network=False, qmp=root / "qmp.sock", cpus=args.cpus)
    qmp = None
    try:
        guest.until("minik> ", timeout=90)
        baseline = free_pages(guest.command("mem"))
        for mode, marker in [("", "native shell/child/input/cancel/exit/reopen OK"),
                             ("fault", "fault 6"), ("exit", "exit status 23"),
                             ("dropid", "identity retired"), ("", "native shell/child/input/cancel/exit/reopen OK")]:
            output = guest.command(f"/data/terminal-probe {mode}", timeout=180)
            contains(output, marker)
            assert free_pages(guest.command("mem")) == baseline, output
        contains(guest.command("control run 1001 1001 0 /data/terminal-probe denied"), "terminal-probe: denied")
        assert free_pages(guest.command("mem")) == baseline
        contains(guest.command("/data/terminal-probe | cat", timeout=180), "native shell/child/input/cancel/exit/reopen OK")
        assert free_pages(guest.command("mem")) == baseline
        send(guest, "/data/terminal-probe hold &")
        held = guest.until("terminal-probe: holding pid=") + guest.until("\n")
        pid = int(re.search(r"holding pid=(\d+)", held)[1])
        guest.pending.clear()
        guest.command(f"kill {pid}")
        assert free_pages(guest.command("mem")) == baseline
        qmp = Monitor(root / "qmp.sock")
        send(guest, "/data/minikwm term --trace")
        guest.until("F10 exit", timeout=90)
        guest.until("minik> ", timeout=90)
        contains(command(guest, qmp, "pwd"), "\n/\n")
        contains(command(guest, qmp, "echo native-graphical-child"), "\nnative-graphical-child\n")
        time.sleep(0.8)
        before = screenshot(qmp, root / "01-shell.ppm")
        # Pixel evidence of actual native glyphs, not the mirrored serial trace.
        # Find a complete 'native-graphical-child' row in the real terminal client.
        # Compare every 5x7 cell to the repository's authored glyph table.
        source = (ROOT / "apps/src/wm.rs").read_text()
        glyphs = {}
        for char, numbers in re.findall(r"b'(.)'\s*=>\s*\[([0-9, ]+)\]", source):
            glyphs[char] = [int(number) for number in numbers.split(",")]
        needle = "native-graphical-child"
        matches = framebuffer_rows(before, needle, glyphs)
        assert matches, "native child output is not present in framebuffer glyphs"
        # Focus another window; text must not reach the terminal.
        keys(qmp, "f6")
        guest.until("errors=0")
        text(qmp, "echo forbidden\r")
        keys(qmp, "f6")
        guest.until("errors=0")
        keys(qmp, "f6")
        guest.until("errors=0")
        contains(command(guest, qmp, "echo focused-only"), "\nfocused-only\n")
        assert b"forbidden" not in guest.transcript
        contains(command(guest, qmp, "terminal cooked"), "minik> ")
        guest.pending.clear()
        text(qmp, "cat -\r")
        time.sleep(0.4)
        text(qmp, "interactive-line\r")
        guest.until("interactive-line", timeout=90)
        guest.until("interactive-line", timeout=90)
        keys(qmp, "ctrl", "d")
        guest.until("minik> ", timeout=90)
        guest.pending.clear()
        text(qmp, "cat -\r")
        time.sleep(0.4)
        keys(qmp, "ctrl", "c")
        guest.until("minik> ", timeout=90)
        command(guest, qmp, "terminal raw")
        if args.nano:
            guest.pending.clear()
            text(qmp, "/data/nano /data/note.txt\r")
            guest.until("alpha", timeout=90)
            time.sleep(1)
            text(qmp, "X")
            time.sleep(1)
            nano_image = screenshot(qmp, root / "02-nano-edit.ppm")
            assert framebuffer_rows(nano_image, "Xalpha", glyphs) == [1], "nano edit missing from real pixels"
            keys(qmp, "ctrl", "o")
            guest.until("Write to File:", timeout=90)
            keys(qmp, "ret")
            guest.until("Wrote", timeout=90)
            time.sleep(1)
            keys(qmp, "ctrl", "x")
            guest.until("minik> ", timeout=90)
            contains(command(guest, qmp, "cat /data/note.txt"), "Xalpha\nbeta\n")
        if args.vim:
            guest.pending.clear()
            text(qmp, "/data/vim -u NONE -i NONE -T ansi /data/vim-note.txt\r")
            guest.until("alpha", timeout=90)
            time.sleep(1)
            text(qmp, "iX")
            keys(qmp, "esc")
            time.sleep(1)
            vim_image = screenshot(qmp, root / "02-vim-edit.ppm")
            assert framebuffer_rows(vim_image, "Xalpha", glyphs) == [0], "Vim edit missing from real pixels"
            text(qmp, ":wq\r")
            guest.until("minik> ", timeout=90)
            contains(command(guest, qmp, "cat /data/vim-note.txt"), "Xalpha\nbeta\n")
            contains(command(guest, qmp,
                             "python -c print(open('/data/vim-note.txt').read() == 'Xalpha\\nbeta\\n')"),
                     "\nTrue\n")
        contains(command(guest, qmp, "source /data/scroll.sh"), "scroll-39\n")
        time.sleep(1)
        scrolled = screenshot(qmp, root / "03-scroll.ppm")
        assert framebuffer_rows(scrolled, "scroll-39", glyphs), "last line not rendered after scrolling"
        assert not framebuffer_rows(scrolled, "scroll-00", glyphs), "old line retained outside bounded grid"
        # Keep terminal usable after title-bar movement.
        move(qmp, 100 - before[0] // 2, 190 - before[1] // 2)
        mouse(qmp, button=True)
        mouse(qmp, dx=30, dy=-20)
        mouse(qmp, button=False)
        contains(guest.until("errors=0", timeout=90), "window=94,160")
        contains(command(guest, qmp, "echo moved-window"), "\nmoved-window\n")
        time.sleep(0.8)
        moved = screenshot(qmp, root / "04-moved-terminal.ppm")
        assert pixel(moved, 99, 163) == (0x16, 0x7b, 0x80)
        assert framebuffer_rows(moved, "moved-window", glyphs, left=104, top=194)
        command(guest, qmp, "exit", marker="terminal: shell exited status=0")
        time.sleep(1)
        screenshot(qmp, root / "05-shell-exit.ppm")
        keys(qmp, "f10")
        contains(guest.until("minik> ", timeout=90), "minikwm: stopped")
        assert free_pages(guest.command("mem")) == baseline
        # A second launch with a blocked reader exercises forced close/drain.
        send(guest, "/data/minikwm term --trace")
        guest.until("F10 exit", timeout=90)
        guest.until("minik> ", timeout=90)
        command(guest, qmp, "terminal cooked")
        text(qmp, "cat -\r")
        time.sleep(0.4)
        keys(qmp, "f10")
        contains(guest.until("minik> ", timeout=90), "minikwm: stopped")
        assert free_pages(guest.command("mem")) == baseline
        contains(guest.command("cat /etc/motd"), "our own Rust kernel")
        contains(guest.command("probe irq"), "disk-line=")
        assert free_pages(guest.command("mem")) == baseline
        results = dict(cpus=args.cpus, baseline_free_pages=baseline, final_free_pages=baseline,
                       framebuffer_child_rows=matches, nano_edit_save=bool(args.nano), bounded_scroll=True,
                       vim_edit_save=bool(args.vim),
                       contract="255 open shell / 256 input / 257 output / 258 drain-close",
                       keyboard="QMP send-key -> genuine i8042 PS2 -> focused native terminal")
        (root / "evidence.json").write_text(json.dumps(results, indent=2) + "\n")
        guest.halt()
        print(f"PASS graphical terminal {results}\nEvidence: {root}")
    except Exception:
        print(guest.transcript.decode(errors="replace")[-24000:])
        raise
    finally:
        if qmp:
            qmp.close()
        (root / "serial.log").write_bytes(guest.transcript)
        guest.close()


if __name__ == "__main__":
    main()
