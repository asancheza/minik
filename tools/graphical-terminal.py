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

def native_font(size=16):
    sizes = (8, 12, 16, 24, 32)
    size = sizes[0 if size <= 9 else 1 if size <= 13 else 2 if size <= 19 else 3 if size <= 27 else 4]
    width, height = (size * 3 + 4) // 5, size + (size + 3) // 4
    data = (ROOT / "apps/assets/mono-gray.bin").read_bytes()
    data = bytes(value for byte in data for value in ((byte>>4)*17,(byte&15)*17))
    offset = sum(95 * ((previous * 3 + 4) // 5) * (previous + (previous + 3) // 4)
                 for previous in sizes if previous < size)
    area = width * height
    return {chr(code): [data[offset + (code-32)*area+y*width:offset+(code-32)*area+(y+1)*width]
                       for y in range(height)] for code in range(32,127)}


def framebuffer_rows(image, needle, glyphs, left=160, top=172, cursor=None, scale=1):
    matches = []
    for row in range(24):
        matched = True
        for col, char in enumerate(needle):
            for y, coverage in enumerate(glyphs[char]):
                for x, alpha in enumerate(coverage):
                    actual = pixel(image, (left + col * 10) * scale + x,
                                   (top + row * 20) * scale + y)
                    expected = tuple((bg*(255-alpha)+fg*alpha+127)//255
                                     for bg,fg in zip((9,27,41),(0xdc,0xe6,0xeb)))
                    if cursor == (col,row) and y >= 18 * scale:
                        expected = (0xdc,0xe6,0xeb)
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
        # Compare all 10x20 pixels, including fractional grayscale coverage, to the real atlas.
        glyphs = native_font()
        assert any(0 < alpha < 255 for row in glyphs["A"] for alpha in row)
        needle = "native-graphical-child"
        matches = framebuffer_rows(before, needle, glyphs)
        assert matches, "native child output is not present in framebuffer glyphs"
        keys(qmp,"f11")
        guest.until("fullscreen=true frame complete",timeout=90)
        full=screenshot(qmp,root/"01-fullscreen-shell.ppm")
        assert framebuffer_rows(full,needle,glyphs,left=16,top=48)==matches, "fullscreen changed actual80x24 contents"
        keys(qmp,"f11")
        guest.until("fullscreen=false frame complete",timeout=90)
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
        # Repaint traces can split mirrored input; require both actual glyph rows.
        time.sleep(0.8)
        interactive = screenshot(qmp, root / "01-cooked-echo.ppm")
        assert len(framebuffer_rows(interactive, "interactive-line", glyphs)) == 2, \
            "cooked input echo and actual child output must both reach the framebuffer"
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
            assert framebuffer_rows(nano_image, "Xalpha", glyphs, cursor=(1,1)) == [1], "nano edit missing from real pixels"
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
            assert framebuffer_rows(vim_image, "Xalpha", glyphs, cursor=(0,0)) == [0], "Vim edit missing from real pixels"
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
        move(qmp, 240 - before[0] // 2, 134 - before[1] // 2)
        mouse(qmp, button=True)
        mouse(qmp, dx=30, dy=-20)
        mouse(qmp, button=False)
        contains(guest.until("errors=0", timeout=90), "window=174,104")
        contains(command(guest, qmp, "echo moved-window"), "\nmoved-window\n")
        time.sleep(0.8)
        moved = screenshot(qmp, root / "04-moved-terminal.ppm")
        assert pixel(moved, 270, 110) == (0x36, 0x37, 0x40)
        assert framebuffer_rows(moved, "moved-window", glyphs, left=190, top=152)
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
                       font="DejaVu Sans Mono 16px grayscale; exact 10x20 coverage comparisons",
                       fullscreen="F11 preserves actual80x24 contents and restores original geometry",
                       contract="255 open shell / 256 input / 257 output / 258 drain-close",
                       keyboard="QMP send-key -> genuine i8042 PS2 -> focused native terminal")
        owned=[int(n) for n in re.findall(rb"owned=(\d+) name=minikwm ",guest.transcript)]
        assert len(owned)>=2 and max(owned)<=512, "need exact native WM owned-page samples"
        results.update(owned_samples=owned,peak_sampled_owned=max(owned),minimum_headroom=512-max(owned))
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
