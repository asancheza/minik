#!/usr/bin/env python3
"""Play embedded native games using real QEMU PS/2 input on private disks only."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import select
import subprocess
import tempfile
import time

from smoke import Minik, contains, free_pages
from minikwm import Monitor, key, move, provision, screenshot, send, upgrade


def drain(guest, seconds=0.4):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        readable, _, _ = select.select([guest.process.stdout], [], [], 0.05)
        if readable:
            data = os.read(guest.process.stdout.fileno(), 8192)
            assert data, "native QEMU terminated unexpectedly"
            guest.transcript.extend(data)
            guest.pending.extend(data)
    output = bytes(guest.pending).decode(errors="replace")
    guest.pending.clear()
    assert "user panic:" not in output and "MINIK PANIC" not in output, output
    return output


def crop(image, r):
    width, _, data = image
    x, y, w, h = r
    return b"".join(data[((y + row) * width + x) * 3:((y + row) * width + x + w) * 3]
                    for row in range(h))


def count_color(data, rgb):
    return sum(data[i:i + 3] == bytes(rgb) for i in range(0, len(data), 3))


class Play:
    def __init__(self, guest, qmp, root, content, scale, dimensions):
        self.guest, self.qmp, self.root = guest, qmp, root
        self.content, self.scale = content, scale
        self.x, self.y = dimensions[0] // 2, dimensions[1] // 2
        self.index = 0

    def pointer(self, x, y):
        x, y = x * self.scale, y * self.scale
        move(self.qmp, x - self.x, y - self.y)
        self.x, self.y = x, y

    def click(self, x, y, button="left"):
        self.pointer(x, y)
        for down in (True, False):
            self.qmp.command("input-send-event", {"events": [
                {"type": "btn", "data": {"button": button, "down": down}}]})
            time.sleep(0.15)
        drain(self.guest, 0.15)

    def snap(self, name):
        self.pointer(self.content[0] + 180, self.content[1] + 12)
        drain(self.guest, 1.2)
        self.index += 1
        return screenshot(self.qmp, self.root / f"{self.index:02}-{name}.ppm")

    def board(self, image, r):
        return crop(image, tuple(v * self.scale for v in r))


def mines(play):
    x, y, w, h = play.content
    cell = min((w - 16) // 9, (h - 116) // 9, 32)
    assert cell >= 12, "fixture needs playable Mines content bounds"
    board = (x + 8, y + 68, cell * 9, cell * 9)
    initial = play.snap("mines-start")
    before = play.board(initial, board)
    assert count_color(before, (0x53, 0x60, 0x79)) > 1000, "actual hidden tile raster missing"
    first = (board[0] + cell // 2, board[1] + cell // 2)
    last = (board[0] + 8 * cell + cell // 2, board[1] + 8 * cell + cell // 2)
    play.click(*last, "right")
    flagged = play.snap("mines-right-flag")
    assert count_color(play.board(flagged, board), (0xf9, 0xb7, 0x5e)) > 0, "PS2 right-click did not flag"
    play.click(*last)
    assert play.board(play.snap("mines-flag-protected"), board) == play.board(flagged, board)
    play.click(*last, "right")
    play.click(*first)
    revealed = play.snap("mines-first-safe")
    data = play.board(revealed, board)
    assert count_color(data, (0xf7, 0x77, 0x77)) == 0, "first click hit a mine"
    assert count_color(data, (0x29, 0x34, 0x47)) > 0 or data != before, "PS2 reveal did not change real tiles"
    key(play.qmp, "p")
    paused = play.snap("mines-paused")
    time.sleep(1.2)
    assert play.board(play.snap("mines-paused-still"), play.content) == play.board(paused, play.content)
    key(play.qmp, "p")
    key(play.qmp, "right")
    key(play.qmp, "ret")
    play.snap("mines-keyboard")
    # Real gameplay, no mine-map injection: reveal every tile until win/loss.
    finished = None
    for row in range(9):
        for col in range(9):
            play.click(board[0] + col * cell + cell // 2, board[1] + row * cell + cell // 2)
        finished = play.snap(f"mines-play-row-{row}")
        if count_color(play.board(finished, board), (0xf7, 0x77, 0x77)) > 0:
            break
    assert count_color(play.board(finished, board), (0xf7, 0x77, 0x77)) > 0, "complete play must expose terminal-state mine tiles"
    for _ in range(3):
        play.click(x + 30, y + 16)
        restarted = play.snap("mines-restart")
        assert play.board(restarted, board) == before, "restart did not reset tiles/cursor/flags"
    return {"first_click_safe": True, "right_click_flag": True, "flag_protected": True,
            "pause": True, "played_to_terminal_state": True, "mouse_restarts": 3}


def tetris(play):
    x, y, w, h = play.content
    cell = min((w - 132) // 10, (h - 76) // 18, 28)
    assert cell >= 8, "fixture needs playable block content bounds"
    board = (x + 8, y + 44, cell * 10, cell * 18)
    key(play.qmp, "r")
    key(play.qmp, "p")
    paused = play.snap("blocks-paused")
    trace = rb"game=tetris x=(-?\d+) y=(-?\d+) rotation=(\d+) score=(\d+) lines=(\d+) lost=(true|false) paused=(true|false)"

    def state():
        states = re.findall(trace, play.guest.transcript)
        assert states, "production --trace did not report native game state"
        return states[-1]

    frozen = state()
    assert frozen[-1] == b"true", "PS2 pause did not reach native game"
    time.sleep(1.2)
    assert play.board(play.snap("blocks-paused-still"), play.content) == play.board(paused, play.content)
    assert state() == frozen, "paused native gravity advanced behind hidden tiles"
    key(play.qmp, "p")
    started = play.snap("blocks-start")
    assert count_color(play.board(started, board), (0xf9, 0xb7, 0x5e)) > 0, "active native blocks missing"
    key(play.qmp, "left")
    key(play.qmp, "up")
    moved = play.snap("blocks-move-rotate")
    assert play.board(moved, board) != play.board(started, board), "PS2 move/rotation did not change blocks"
    assert state()[0] == b"2" and state()[2] == b"1", "native keyboard did not move and rotate"
    time.sleep(1.0)
    gravity = play.snap("blocks-gravity")
    assert play.board(gravity, board) != play.board(moved, board), "timed gravity did not move blocks"
    key(play.qmp, "spc")
    locked = play.snap("blocks-hard-drop")
    assert count_color(play.board(locked, board), (0x57, 0xd8, 0xc3)) > 0, "hard-drop did not lock actual blocks"
    assert int(state()[3]) > 0, "hard-drop score did not advance"
    # Drop repeatedly in the center until collision prevents a new spawn.
    for _ in range(40):
        key(play.qmp, "spc")
    finished = play.snap("blocks-game-over")
    assert count_color(play.board(finished, board), (0xf9, 0xb7, 0x5e)) == 0, "stacking did not reach loss"
    assert state()[-2] == b"true", "native stack did not reach game-over"
    for _ in range(3):
        play.click(x + 30, y + 16)
        reset = play.snap("blocks-restart")
        assert count_color(play.board(reset, board), (0x57, 0xd8, 0xc3)) == 0, "restart retained settled blocks"
        assert count_color(play.board(reset, board), (0xf9, 0xb7, 0x5e)) > 0, "restart did not spawn a live piece"
        assert state()[3] == b"0" and state()[-2:] == (b"false", b"false"), "native restart retained score/loss/pause"
    return {"pause": True, "ps2_move_rotate": True, "timed_gravity": True,
            "hard_drop_lock": True, "stacked_to_loss": True, "mouse_restarts": 3}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", type=Path, required=True)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--evidence", type=Path, required=True)
    parser.add_argument("--content", required=True, help="actual logical game client x,y,w,h")
    parser.add_argument("--scale", type=int, choices=(1, 2), default=1)
    parser.add_argument("--cpus", type=int, choices=(2, 4), default=2)
    parser.add_argument("--mode", choices=("both", "mines", "tetris"), default="both")
    args = parser.parse_args()
    content = tuple(map(int, args.content.split(",")))
    assert len(content) == 4 and min(content) >= 0
    args.evidence.mkdir(parents=True, exist_ok=True)
    root = Path(tempfile.mkdtemp(prefix="native-games-", dir=args.evidence)).resolve()
    blank, disk = root / "blank.img", root / "games.img"
    provision(blank)
    guest = Minik(iso=args.iso, disk=blank, network=False, cpus=args.cpus)
    try:
        guest.until("minik> ", timeout=90)
        guest.halt()
    finally:
        (root / "format.log").write_bytes(guest.transcript)
        guest.close()
    stripped = root / "minikwm.elf"
    subprocess.run(["x86_64-linux-gnu-objcopy", "--strip-all", args.binary, stripped], check=True)
    upgrade(blank, disk, additions=[f"/data/minikwm={stripped}"])
    results = {"cpus": args.cpus, "scale": args.scale, "content": content,
               "production_elf_sha256": hashlib.sha256(args.binary.read_bytes()).hexdigest()}
    guest = Minik(iso=args.iso, disk=disk, network=False, qmp=root / "qmp.sock", cpus=args.cpus)
    qmp = None
    try:
        guest.until("minik> ", timeout=90)
        baseline = free_pages(guest.command("mem"))
        qmp = Monitor(root / "qmp.sock")
        samples = []

        def sample(pid, mode, stage):
            drain(guest)
            output = guest.command("top", timeout=90)
            row = re.search(rf"^{pid} \d+ \d+ (\d+) .* minikwm$", output, re.M)
            assert row, output
            frames = int(row[1])
            assert frames <= 512, "per-process syscall193 exceeds default quota"
            samples.append({"mode": mode, "stage": stage, "frames": frames})

        for mode, play_game in (("mines", mines), ("tetris", tetris)):
            if args.mode not in ("both", mode):
                continue
            send(guest, f"/data/minikwm --trace --scale {args.scale} {mode} &")
            ready = guest.until("minikwm: ready", timeout=90) + drain(guest, 1)
            pid = int(re.search(r"display: acquired pid=(\d+)", ready)[1])
            image = screenshot(qmp, root / f"{mode}-ready.ppm")
            assert image[0] >= 1024 and image[1] >= 768, "actual native framebuffer required"
            sample(pid, mode, "ready")
            play = Play(guest, qmp, root, content, args.scale, image[:2])
            results[mode] = play_game(play)
            sample(pid, mode, "played-and-restarted")
            key(qmp, "f10")
            guest.until("minikwm: stopped", timeout=90)
            drain(guest)
            assert free_pages(guest.command("mem")) == baseline, "close leaked native process/display resources"
        results.update(own_frames_syscall193=samples, baseline_free=baseline, final_free=baseline)
        (root / "evidence.json").write_text(json.dumps(results, indent=2) + "\n")
        guest.halt()
        print(f"PASS native graphical PS2 games: {results}\nEvidence: {root}")
    finally:
        if qmp:
            qmp.close()
        (root / "serial.log").write_bytes(guest.transcript)
        guest.close()


if __name__ == "__main__":
    main()
