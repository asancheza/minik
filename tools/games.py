#!/usr/bin/env python3
"""Drive the native games and shared rule probes in a private real QEMU guest."""
import re
import sys
import time

from smoke import Minik, ROOT, contains, free_pages

FOOTER = {
    "snake": "180 ms per step | walls are fatal | 80x24 minimum",
    "mines": "Native Minesweeper | 9x9 board, 10 mines",
}
RESTORE = "\x1b[0m\x1b[?25h\x1b[?1049l"


def send(guest, data):
    guest.process.stdin.write(data)
    guest.process.stdin.flush()


def frame(guest, mode):
    output = guest.until(FOOTER[mode], timeout=5)
    contains(output, "MINIK SNAKE" if mode == "snake" else "MINIK MINESWEEPER")
    assert "panic" not in output.lower(), output
    return output


def start(guest, mode):
    send(guest, f"games {mode}\r".encode())
    output = frame(guest, mode)
    contains(output, "\x1b[?1049h\x1b[?25l")
    return output


def key(guest, mode, data):
    send(guest, data)
    return frame(guest, mode)


def quit_game(guest, data):
    begin = time.monotonic()
    send(guest, data)
    output = guest.until("minik> ", timeout=3)
    contains(output, RESTORE)
    assert time.monotonic() - begin < 3


def head(output):
    rows = re.findall(r"\|([ @o*]{24})\|", output)
    assert len(rows) == 14, output
    return next((row.index("@"), y) for y, row in enumerate(rows) if "@" in row)


def snake(guest):
    initial = start(guest, "snake")
    assert head(initial) == (12, 7), initial
    moved = frame(guest, "snake")
    assert head(moved) == (13, 7), moved
    # Paused input remains responsive, with no autonomous redraws/movement.
    paused = key(guest, "snake", b"p")
    contains(paused, "Paused")
    position = head(paused)
    time.sleep(0.5)
    still = key(guest, "snake", b"x")
    assert head(still) == position and "Paused" in still, still
    resumed = key(guest, "snake", b" ")
    contains(resumed, "Playing")
    contains(key(guest, "snake", b"rp"), "Paused")
    # Queue two turns before the next tick: only the first may be accepted.
    key(guest, "snake", b"p\x1b[Aa")
    output = frame(guest, "snake")
    assert head(output) == (12, 6), output
    for _ in range(10):
        if "Lost - r to restart" in output:
            break
        output = frame(guest, "snake")
    contains(output, "Lost - r to restart")
    contains(key(guest, "snake", b"rp"), "Paused")
    assert head(key(guest, "snake", b"x")) == (12, 7)
    for _ in range(12):
        contains(key(guest, "snake", b"rp"), "Score: 0 | Paused")
    quit_game(guest, b"\x1b[\x03")


def mines(guest):
    output = start(guest, "mines")
    contains(output, "Safe: 0/71")
    # A partial CSI must retain state, and Right must not act as Enter.
    send(guest, b"\x1b[")
    time.sleep(0.05)
    output = key(guest, "mines", b"C")
    contains(output, "Cursor: 2,1")
    contains(output, "Safe: 0/71")
    contains(key(guest, "mines", b"f"), "[F]")
    contains(key(guest, "mines", b"\r"), "Safe: 0/71")
    contains(key(guest, "mines", b"f"), "Flags: 0/10")
    output = key(guest, "mines", b" ")
    assert "Lost" not in output and "Safe: 0/71" not in output, output
    for data, expected in [(b"s", "2,2"), (b"a", "1,2"), (b"w", "1,1"),
                           (b"d", "2,1"), (b"\x1bOB", "2,2"),
                           (b"\x1bOD", "1,2")]:
        contains(key(guest, "mines", data), "Cursor: " + expected)
    for _ in range(12):
        output = key(guest, "mines", b"r")
        contains(output, "Safe: 0/71 | Flags: 0/10")
        contains(output, "Cursor: 1,1")
        # Enter is a reveal, not a cursor movement.
        output = key(guest, "mines", b"\r")
        contains(output, "Cursor: 1,1")
        assert "Lost" not in output and "Safe: 0/71" not in output, output
    # Walk the whole board until an actual mine is revealed.
    for y in range(9):
        for x in range(9):
            output = key(guest, "mines", b" ")
            if "Lost" in output or "Won" in output:
                break
            if x < 8:
                key(guest, "mines", b"d" if y % 2 == 0 else b"a")
        if "Lost" in output or "Won" in output:
            break
        if y < 8:
            key(guest, "mines", b"s")
    assert "Lost - r to restart" in output or "Won - r to restart" in output, output
    assert output.count("*") == 10, output
    contains(key(guest, "mines", b"r"), "Safe: 0/71")
    quit_game(guest, b"q")


def main():
    guest = Minik(network=False)
    try:
        guest.until("minik> ")
        guest.command("touch /tmp/games-out")
        baseline = free_pages(guest.command("mem"))
        contains(guest.command("probe games"), "typed keys, legacy mappings and partial-sequence quit OK")
        assert free_pages(guest.command("mem")) == baseline
        contains(guest.command("games"), "usage: games snake | games mines")
        contains(guest.command("games invalid"), "sh: exit status 2")
        for mode in ("snake", "mines"):
            for suffix in ("| cat", "> /tmp/games-out", "< /etc/motd", "< /etc/motd > /tmp/games-out"):
                output = guest.command(f"games {mode} {suffix}")
                contains(output, "games: interactive console input and output required")
                contains(output, "sh: exit status 1")
                assert "\x1b" not in output, output
                assert guest.command("cat /tmp/games-out") == "minik> "
            assert free_pages(guest.command("mem")) == baseline
        snake(guest)
        assert free_pages(guest.command("mem")) == baseline
        mines(guest)
        assert free_pages(guest.command("mem")) == baseline
        for mode in ("snake", "mines"):
            for quit_key in (b"q", b"\x03", b"\x1b[q", b"\x1bO\x03") * 3:
                start(guest, mode)
                quit_game(guest, quit_key)
                assert free_pages(guest.command("mem")) == baseline
        guest.halt()
        print("games: native rules, both TUIs, timing/pause/restart, keys, stdio and exact page baselines OK")
    except Exception:
        sys.stderr.write(guest.transcript.decode(errors="replace")[-20000:])
        raise
    finally:
        guest.close()
        (ROOT / "build/games-test.log").write_bytes(guest.transcript)


if __name__ == "__main__":
    main()
