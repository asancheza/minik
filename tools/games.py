#!/usr/bin/env python3
"""Drive the native games and shared rule probes in a private real QEMU guest."""
import re
import struct
import sys
import time

from smoke import Minik, ROOT, contains, free_pages

FOOTER = {
    "snake": "180 ms per step | walls are fatal | 80x24 minimum",
    "mines": "Native Minesweeper | 9x9 board, 10 mines",
    "connect4": "Native Connect4 | 7x6 board | 80x24 minimum",
}
RESTORE = "\x1b[0m\x1b[?25h\x1b[?1049l"


def send(guest, data):
    guest.process.stdin.write(data)
    guest.process.stdin.flush()


def frame(guest, mode):
    output = guest.until(FOOTER[mode], timeout=5)
    contains(output, {"snake": "MINIK SNAKE", "mines": "MINIK MINESWEEPER",
                      "connect4": "MINIK CONNECT4"}[mode])
    assert "panic" not in output.lower(), output
    return output


def start(guest, mode):
    send(guest, f"{mode}\r".encode())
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


def connect4(guest):
    output = start(guest, "connect4")
    contains(output, "Player 1 to move | Moves: 0")
    contains(output, "Column: 4")
    send(guest, b"\x1b[")
    time.sleep(0.05)
    output = key(guest, "connect4", b"C")
    contains(output, "Column: 5")
    contains(output, "Moves: 0")
    contains(key(guest, "connect4", b"\x1bOD"), "Column: 4")
    contains(key(guest, "connect4", b"AAAAAAAA"), "Column: 1")
    for move in range(1, 7):
        output = key(guest, "connect4", b"\r" if move % 2 else b" ")
        contains(output, f"Player {move % 2 + 1} to move | Moves: {move}")
    contains(output, "| O  .  .  .  .  .  . |")
    contains(output, "| X  .  .  .  .  .  . |")
    output = key(guest, "connect4", b"\r")
    contains(output, "Column full - choose another column")
    contains(output, "Player 1 to move | Moves: 6")
    contains(key(guest, "connect4", b"DDDDDDDD"), "Column: 7")
    contains(key(guest, "connect4", b"r"), "Player 1 to move | Moves: 0")

    def play(columns):
        selected = 3
        for column in columns:
            data = b"d" * (column - selected) if column >= selected else b"a" * (selected - column)
            output = key(guest, "connect4", data + b"\r")
            selected = column
        return output

    output = play([0, 1, 0, 1, 0, 1, 0])
    contains(output, "Player 1 wins! | Moves: 7")
    contains(key(guest, "connect4", b" "), "Round finished - r to restart")
    for _ in range(12):
        contains(key(guest, "connect4", b"r"), "Player 1 to move | Moves: 0")
    draw = [1, 1, 6, 6, 2, 3, 1, 6, 6, 6, 3, 3, 2, 1, 3, 4, 4, 3, 1, 6, 3,
            4, 1, 0, 0, 5, 4, 2, 0, 0, 0, 2, 2, 0, 4, 5, 5, 5, 2, 4, 5, 5]
    output = play(draw)
    contains(output, "Draw! | Moves: 42")
    contains(key(guest, "connect4", b"r"), "Player 1 to move | Moves: 0")
    quit_game(guest, b"\x1bO\x03")


def resources(guest):
    pages = free_pages(guest.command("mem"))
    output = guest.command("control group")
    match = re.search(r"pages=(\d+)/\d+ tasks=(\d+)/\d+ processes=(\d+)", output)
    assert match, output
    usage = tuple(int(value) for value in match.groups())
    assert usage[1:] == (3, 3), output
    return pages, usage


def executables(guest):
    binaries = []
    nodes = set()
    for name in FOOTER:
        image = (ROOT / f"target/x86_64-unknown-none/release/{name}").read_bytes()
        assert image[:7] == b"\x7fELF\x02\x01\x01" and struct.unpack_from("<H", image, 16)[0] == 2
        offset = struct.unpack_from("<Q", image, 32)[0]
        size, count = struct.unpack_from("<HH", image, 54)
        assert all(struct.unpack_from("<I", image, offset + i * size)[0] not in (2, 3)
                   for i in range(count)), f"{name} must be a static ELF"
        binaries.append(image)
        output = guest.command(f"control stat /bin/{name}")
        contains(output, f"size={len(image)}")
        match = re.search(r"node=(\d+)", output)
        assert match, output
        nodes.add(int(match[1]))
    assert len(set(binaries)) == len(nodes) == 3, "three distinct native ELF images and nodes required"
    contains(guest.command("games"), "not found")


def main():
    guest = Minik(network=False)
    try:
        guest.until("minik> ")
        guest.command("touch /tmp/games-out")
        baseline = resources(guest)
        executables(guest)
        output = guest.command("probe games")
        contains(output, "typed keys, legacy mappings and partial-sequence quit OK")
        contains(output, "Connect4 gravity, turns, full columns, four win directions, draw and restart OK")
        assert resources(guest) == baseline
        for mode in FOOTER:
            contains(guest.command(f"{mode} --help"), f"usage: {mode}")
            contains(guest.command(f"{mode} invalid"), "sh: exit status 2")
            contains(guest.command(f"{mode} --help extra"), "sh: exit status 2")
            for suffix in ("| cat", "> /tmp/games-out", "< /etc/motd", "< /etc/motd > /tmp/games-out"):
                output = guest.command(f"{mode} {suffix}")
                contains(output, f"{mode}: interactive console input and output required")
                contains(output, "sh: exit status 1")
                assert "\x1b" not in output, output
                assert guest.command("cat /tmp/games-out") == "minik> "
            assert resources(guest) == baseline
        snake(guest)
        assert resources(guest) == baseline
        mines(guest)
        assert resources(guest) == baseline
        connect4(guest)
        assert resources(guest) == baseline
        for mode in FOOTER:
            for quit_key in (b"q", b"\x03", b"\x1b[q", b"\x1bO\x03") * 3:
                start(guest, mode)
                quit_game(guest, quit_key)
                assert resources(guest) == baseline
        guest.halt()
        print("games: three distinct static ELFs, native rules/TUIs, timing/pause/restart, "
              "keys, stdio and exact page/process/task baselines OK")
    except Exception:
        sys.stderr.write(guest.transcript.decode(errors="replace")[-20000:])
        raise
    finally:
        guest.close()
        (ROOT / "build/games-test.log").write_bytes(guest.transcript)


if __name__ == "__main__":
    main()
