#!/usr/bin/env python3
"""Exercise the modern graphical Terminal and genuine tmux on fresh guest disks."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import runpy
import subprocess
import tempfile

from smoke import Minik, ROOT, contains, free_pages
from minikwm import Monitor, key, mouse, move, provision, screenshot, send, upgrade

terminal = runpy.run_path(str(ROOT / "tools/graphical-terminal.py"))
read_for = runpy.run_path(str(ROOT / "tools/boot-choice.py"))["read_for"]
keys = terminal["keys"]


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def text(monitor, value):
    shifted = {"#": "3", "{": "bracket_left", "}": "bracket_right",
               "%": "5", "$": "4", "?": "slash", "+": "equal", "&": "7"}
    for char in value:
        if char in shifted:
            keys(monitor, "shift", shifted[char])
        else:
            terminal["text"](monitor, char)


def command(guest, monitor, value):
    guest.pending.clear()
    text(monitor, value + "\r")
    output = guest.until("minik> ", timeout=120)
    assert "MINIK PANIC" not in output and "user panic:" not in output, output
    return output


def boot(guest, socket, menu):
    monitor = Monitor(socket)
    if menu:
        read_for(guest, 6)
        waiting = guest.transcript.decode(errors="replace")
        contains(waiting, "Graphical desktop")
        contains(waiting, "Command line")
        assert "minik> " not in waiting, "refuse boot-menu keys after guest shell has started"
        key(monitor, "down")
        key(monitor, "ret")
    guest.until("minik> ", timeout=120)
    return monitor


def pane_rows(image, labels, scale):
    glyphs = terminal["native_font"](16 * scale)
    found = {}
    for label in labels:
        found[label] = []
        for column in (0, 39, 40, 41):
            rows = terminal["framebuffer_rows"](
                image, label, glyphs, left=160 + column * 10, top=172, scale=scale)
            found[label].extend((column, row) for row in rows)
        assert found[label], f"{label}: real framebuffer lacks full-RGB native glyphs"
    assert any(column < 39 for column, _ in found[labels[0]])
    assert any(column >= 39 for column, _ in found[labels[1]])
    return found


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", type=Path, required=True)
    parser.add_argument("--host", type=Path, required=True)
    parser.add_argument("--tmux", type=Path, required=True)
    parser.add_argument("--terminfo", type=Path, required=True, help="actual compiled xterm entry")
    parser.add_argument("--runtime-revision", required=True, help="frozen modern runtime commit, not an old release kernel")
    parser.add_argument("--evidence", type=Path, required=True)
    parser.add_argument("--cpus", type=int, choices=(2, 4), default=2)
    parser.add_argument("--scale", type=int, choices=(1, 2), default=1)
    parser.add_argument("--boot-menu", action="store_true", help="ISO waits for the graphical/CLI boot choice")
    args = parser.parse_args()
    assert re.fullmatch(r"[a-f0-9]{40}", args.runtime_revision)
    inputs = {name: getattr(args, name).resolve() for name in ("iso", "host", "tmux", "terminfo")}
    assert all(path.is_file() and not path.is_symlink() for path in inputs.values())
    hashes = {name: digest(path) for name, path in inputs.items()}
    args.evidence.mkdir(parents=True, exist_ok=True)
    root = Path(tempfile.mkdtemp(prefix=f"desktop-tmux-{args.cpus}-{args.scale}-",
                                dir=args.evidence)).resolve()
    blank, disk = root / "blank.img", root / "desktop.img"
    qemu_args = ("-vga", "std", "-global", "VGA.vgamem_mb=32")
    provision(blank)
    guest = Minik(iso=inputs["iso"], disk=blank, network=False, cpus=args.cpus,
                  qmp=root / "format.sock", qemu_args=qemu_args)
    monitor = None
    try:
        monitor = boot(guest, root / "format.sock", args.boot_menu)
        guest.halt()
    finally:
        if monitor:
            monitor.close()
        (root / "format.log").write_bytes(guest.transcript)
        guest.close()
    blank_hash = digest(blank)
    additions = [f"/data/terminfo/x/xterm={inputs['terminfo']}"]
    for name in ("host", "tmux"):
        stripped = root / f"{name}.elf"
        subprocess.run(["x86_64-linux-gnu-objcopy", "--strip-all",
                        inputs[name], stripped], check=True)
        additions.append(f"/data/{'minikwm' if name == 'host' else 'tmux'}={stripped}")
    environment = root / "tmux-env"
    environment.write_text("export PATH=/bin:/data\nexport TERM=xterm\n"
                           "export TERMINFO=/data/terminfo\nexport SHELL=/bin/sh\n")
    additions.append(f"/data/tmux-env={environment}")
    scroll = root / "scroll.sh"
    scroll.write_text("".join(f"echo scroll-{index:02d}\n" for index in range(40)))
    additions.append(f"/data/scroll.sh={scroll}")
    if args.scale == 2:
        for name in ("mono-large.bin", "inter-gray-32.bin"):
            additions.append(f"/data/{name}={ROOT / 'apps/assets' / name}")
    upgrade(blank, disk, version=5, additions=additions)
    installed = digest(disk)
    socket = root / "qmp.sock"
    guest = Minik(iso=inputs["iso"], disk=disk, network=False, cpus=args.cpus,
                  qmp=socket, qemu_args=qemu_args)
    monitor = None
    try:
        monitor = boot(guest, socket, args.boot_menu)
        baseline = free_pages(guest.command("mem"))
        nested = guest.command("control run 1000 1000 0 sh")
        assert "PERMISSION" not in nested and "sh: claim" not in nested, nested
        contains(guest.command("control id"), "uid=1000 gid=1000")
        contains(guest.command("echo nested-console-ok"), "nested-console-ok\n")
        guest.command("exit")
        contains(guest.command("control id"), "uid=0 gid=0")
        assert free_pages(guest.command("mem")) == baseline, "nested shell frames leaked"
        send(guest, f"/data/minikwm --desktop-profile apps --scale {args.scale} --trace")
        guest.until("minikwm: ready", timeout=120)
        read_for(guest, 1)
        keys(monitor, "esc")
        read_for(guest, 1)
        keys(monitor, "meta_l", "8")
        guest.until("terminal: ready", timeout=120)
        guest.until("minik> ", timeout=120)
        keys(monitor, "meta_l", "d")
        read_for(guest, 1)
        hidden_start = len(guest.transcript)
        text(monitor, "echo hidden-terminal-key\r")
        read_for(guest, 1)
        assert b"hidden-terminal-key" not in guest.transcript[hidden_start:], "hidden Terminal accepted input"
        screenshot(monitor, root / "00-hidden-terminal.ppm")
        keys(monitor, "meta_l", "8")
        read_for(guest, 1)
        contains(command(guest, monitor, "echo visible-focus-ok"), "\nvisible-focus-ok")
        glyphs = terminal["native_font"](16 * args.scale)
        command(guest, monitor, "terminal cooked")
        guest.pending.clear()
        text(monitor, "cat -\r")
        read_for(guest, 1)
        text(monitor, "interactive-line\r")
        read_for(guest, 1)
        interactive = screenshot(monitor, root / "00-interactive-child.ppm")
        assert len(terminal["framebuffer_rows"](
            interactive, "interactive-line", glyphs, scale=args.scale)) == 2, \
            "cooked input echo and genuine cat output must both reach the framebuffer"
        guest.pending.clear()
        keys(monitor, "ctrl", "d")
        guest.until("minik> ", timeout=120)
        contains(command(guest, monitor, "echo child-eof-$?"), "\nchild-eof-0")
        guest.pending.clear()
        text(monitor, "cat -\r")
        read_for(guest, 1)
        keys(monitor, "ctrl", "c")
        guest.until("minik> ", timeout=120)
        cancelled = command(guest, monitor, "echo cancel-status-$?")
        cancel_status = int(re.search(r"\ncancel-status-(-?\d+)", cancelled)[1])
        assert cancel_status != 0, "cancelled native child reported success"
        command(guest, monitor, "terminal raw")
        contains(command(guest, monitor, "source /data/scroll.sh"), "scroll-39\n")
        read_for(guest, 1)
        scrolled = screenshot(monitor, root / "00-bounded-scroll.ppm")
        assert terminal["framebuffer_rows"](scrolled, "scroll-39", glyphs, scale=args.scale)
        assert not terminal["framebuffer_rows"](scrolled, "scroll-00", glyphs, scale=args.scale)
        keys(monitor, "pgup")
        read_for(guest, 1)
        history = screenshot(monitor, root / "00-scrollback.ppm")
        assert terminal["framebuffer_rows"](history, "scroll-00", glyphs, scale=args.scale)
        keys(monitor, "pgdn")
        read_for(guest, 1)
        command(guest, monitor, "source /data/tmux-env")
        contains(command(guest, monitor, "/data/tmux -V"), "\ntmux 3.5a")
        base = "/data/tmux -S /data/tmux.sock"
        command(guest, monitor, "/data/tmux -D -S /data/tmux.sock &")
        command(guest, monitor, base + " new-session -d -s demo")
        command(guest, monitor, base + " split-window -h -t demo:0")
        labels = ("genuine-pane-one", "genuine-pane-two")
        for pane, label in enumerate(labels):
            command(guest, monitor, base + f" send-keys -t demo:0.{pane} 'echo {label}' C-m")
        guest.pending.clear()
        text(monitor, base + " attach-session -t demo\r")
        read_for(guest, 4)
        image = screenshot(monitor, root / "01-real-panes.ppm")
        assert image[:2] == (1280 * args.scale, 800 * args.scale), image[:2]
        initial_panes = pane_rows(image, labels, args.scale)
        # This is calculated by actual tmux from its native PTY size, not a host reply.
        guest.pending.clear()
        keys(monitor, "ctrl", "b")
        keys(monitor, "shift", "semicolon")
        text(monitor, "display-message 'geom=#{client_width}x#{client_height}'\r")
        guest.until("geom=80x24", timeout=120)
        read_for(guest, 1)
        screenshot(monitor, root / "02-native-geometry.ppm")
        statuses = []
        for index in (1, 2):
            guest.pending.clear()
            keys(monitor, "ctrl", "b")
            keys(monitor, "d")
            contains(guest.until("minik> ", timeout=120), "[detached")
            contains(command(guest, monitor, f"echo detach-{index}-$?"),
                     f"\ndetach-{index}-0")
            sessions = command(guest, monitor, base + " list-sessions")
            assert re.search(r"demo: 1 windows \(created ", sessions), sessions
            statuses.append(0)
            if index == 1:
                guest.pending.clear()
                text(monitor, base + " attach-session -t demo\r")
                read_for(guest, 3)
                pane_rows(screenshot(monitor, root / "03-reattached.ppm"), labels, args.scale)
        command(guest, monitor, base + " kill-server")
        contains(command(guest, monitor, "echo server-killed-$?"), "\nserver-killed-0")
        read_for(guest, 1)
        screenshot(monitor, root / "04-recovered-shell.ppm")
        move(monitor, (240 - 640) * args.scale, (134 - 400) * args.scale)
        mouse(monitor, button=True)
        mouse(monitor, dx=30 * args.scale, dy=-20 * args.scale)
        mouse(monitor, button=False)
        contains(command(guest, monitor, "echo moved-shell-ready"), "\nmoved-shell-ready")
        read_for(guest, 1)
        moved = screenshot(monitor, root / "05-moved-shell.ppm")
        assert terminal["framebuffer_rows"](
            moved, "moved-shell-ready", glyphs, left=190, top=152, scale=args.scale)
        guest.pending.clear()
        text(monitor, "exit\r")
        exited = guest.until("terminal: shell exited status=0 unsupported=", timeout=120)
        exited += guest.until("\n", timeout=120)
        unsupported = int(re.search(r"shell exited status=0 unsupported=(\d+)", exited)[1])
        keys(monitor, "f10")
        contains(guest.until("minik> ", timeout=120), "minikwm: stopped")
        assert free_pages(guest.command("mem")) == baseline, "desktop/tmux/PTY frames leaked"
        contains(guest.command("cat /etc/motd"), "Rust kernel")
        guest.halt()
        assert digest(blank) == blank_hash, "source formatting disk was modified after staging"
        assert {name: digest(path) for name, path in inputs.items()} == hashes
        report = {
            "runtime_revision": args.runtime_revision, "cpus": args.cpus, "ram_mib": 128,
            "scale": args.scale, "inputs": {name: str(path) for name, path in inputs.items()},
            "input_sha256": hashes, "staged_disk_sha256": installed,
            "final_private_disk_sha256": digest(disk),
            "native_ps2_ctrl_b_d_statuses": statuses, "server_survives_detach": True,
            "hidden_keyboard_isolation": "Meta+D blocks command; Meta+8 restores actual shell input",
            "interactive_child": "cooked cat input+output pixels, Ctrl-D exit0, Ctrl-C and shell recovery",
            "cancelled_child_status": cancel_status,
            "bounded_scroll_and_history": "40 real output lines, PageUp history, PageDown live return",
            "terminal_drag": "actual PS2 titlebar movement and child output at translated framebuffer origin",
            "physical_nested_identity_shell": "uid/gid1000 actual input/output/exit and root recovery",
            "client_geometry": "80x24 from actual tmux native PTY",
            "shell_exit_status": 0, "observed_unsupported_ansi_count": unsupported,
            "framebuffer_pane_rows": initial_panes, "baseline_and_final_free_pages": baseline,
            "input_transport": "QMP send-key -> real PS2 -> modern focused Terminal -> guest PTY",
            "stopped": True, "unchanged_input_artifacts": True,
            "limits": ["fixed 80x24 ASCII terminal; not full xterm or POSIX compatibility"],
        }
        (root / "results.json").write_text(json.dumps(report, indent=2) + "\n")
        print(json.dumps(report, indent=2), flush=True)
        print(f"Evidence: {root}", flush=True)
    finally:
        (root / "serial.log").write_bytes(guest.transcript)
        if monitor:
            monitor.close()
        guest.close()


if __name__ == "__main__":
    main()
