#!/usr/bin/env python3
"""Independent three-editor candidate. Default validates inputs; never boots."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import runpy
import shutil
import struct
import time

from minikwm import Monitor, screenshot, send
from smoke import Minik, ROOT, free_pages

control = runpy.run_path(str(ROOT / "tools/control-center.py"))
gui = control["gui"]
keys, text, read_for = gui["keys"], gui["text"], gui["read_for"]
NOTE = "Minik native notes\n\nA real text file on MinikFS.\nOriginal editor, native keyboard and display.\n"
KILO_SAVED = "bytes written on disk"
WM = "45e3e9fd595b0d678fbc67b1207ef4911458d43fffb7cd1d2cfa6e762ca06b8b"
ISO = "d4db612dd9f705aaa08c5e11760a69e29670c7764de0b85f0b6d3a0610116025"
FRAMER = "61a81ae937b0c284006cad607427a77a084c63d3872ace5d5e70a6d065620bbb"
KERNEL = "c1d02db98cd5908cdf6ef0f5d236018f008fbb02462756e5f18d129159a7d906"
PLATFORM = "e6b51be1dea8c590982529e8d4aafc5463303d8e985e74a4f830ec5b5f5a29cd"
OLD_EDITORS = {
    "nano": "e3e649efb47896503b734e3117ac16c6d5e600399d760333e596790e731d2359",
    "kilo": "73f26642654cdc596c67489ed7d135bae340a0b8efff9946fb73db80903d6723",
    "vim": "2610d42e9fc417754cfcf323629125a55839a1fbc0aa959844fc26377f0ad026",
}


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def validate_inputs(directory):
    manifest = json.loads((directory / "manifest.json").read_text())
    assert manifest["status"] == "OFFLINE_SEALED_ALL_THREE_REBUILT_NOT_NATIVE_ACCEPTANCE"
    assert set(manifest["editors"]) == {"nano", "vim", "kilo"}
    for name, editor in manifest["editors"].items():
        assert editor["rebuilt_with_pty_helper"] is True
        assert editor["platform_sha256"] == PLATFORM
        assert editor["sha256"] != OLD_EDITORS[name], "unchanged old editor labeled rebuilt"
    assert manifest["wm_sha256"] == WM and manifest["iso_sha256"] == ISO
    assert manifest["framer_sha256"] == FRAMER and manifest["kernel_sha256"] == KERNEL
    paths = [record["path"] for record in manifest["files"]]
    required = {"boot.iso", "kernel.elf", "seed.img", "framer.py",
                "payloads/minikwm", "payloads/nano", "payloads/vim", "payloads/kilo"}
    assert len(paths) == len(set(paths)) and required <= set(paths)
    checkout_paths = {record["checkout_path"] for record in manifest["files"]
                      if "checkout_path" in record}
    assert {"tools/native-editors.py", "tools/test-native-editors.py",
            "apps/assets/mono-gray.bin"} <= checkout_paths
    for record in manifest["files"]:
        assert not Path(record["path"]).is_absolute() and ".." not in Path(record["path"]).parts
        path = directory / record["path"]
        assert path.is_file() and not path.is_symlink(), path
        assert path.stat().st_size == record["bytes"] and digest(path) == record["sha256"], path
        if "checkout_path" in record:
            relative = Path(record["checkout_path"])
            assert not relative.is_absolute() and ".." not in relative.parts
            checkout = ROOT / relative
            assert checkout.stat().st_size == record["bytes"] and digest(checkout) == record["sha256"], checkout
    assert digest(directory / "boot.iso") == ISO
    assert digest(directory / "kernel.elf") == KERNEL
    assert digest(directory / "framer.py") == FRAMER
    assert digest(directory / "payloads/minikwm") == WM
    for name in ("nano", "vim", "kilo"):
        assert manifest["editors"][name]["rebuilt_with_pty_helper"] is True
        assert digest(directory / "payloads" / name) == manifest["editors"][name]["sha256"]
    return manifest


def verify_disk(path, manifest, edited=True):
    import minikfs5 as fs

    expected = dict(manifest["disk_files_sha256"])
    if edited:
        for name in ("nano", "vim", "kilo"):
            expected["/data/" + name + "-note.txt"] = hashlib.sha256(("X" + NOTE).encode()).hexdigest()
    observed = {}
    with path.open("rb") as image:
        nodes = fs.validate(image)
        limit = struct.unpack_from("<I", fs.read_sector(image, 0), 20)[0]
        data_sector = fs.layout(path.stat().st_size, limit)[2]
        for index, node in nodes.items():
            assert not node[7], "orphan inode retained"
            if node[0] != 1:
                continue
            parts, current = [], index
            while current:
                parts.append(nodes[current][2].decode())
                current = nodes[current][1]
            destination = "/data/" + "/".join(reversed(parts))
            block = struct.unpack_from("<I", fs.read_sector(image, fs.INODES + index), 16)[0]
            remaining, contents = node[3], bytearray()
            while remaining:
                extent = fs.read_sector(image, data_sector + (block - 1) * 8)
                chunk = image.read(min(fs.PAYLOAD, remaining))
                assert chunk, destination
                contents.extend(chunk)
                remaining -= len(chunk)
                block = struct.unpack_from("<I", extent, 8)[0]
            assert not block, "extra allocated file extent"
            observed[destination] = hashlib.sha256(contents).hexdigest()
    assert observed == expected, "saved notes or supposedly unchanged payloads differ"
    return {"files": len(observed), "exact_saved_notes": ["nano", "vim", "kilo"] if edited else [],
            "note_state": "edited-X-prefix" if edited else "original-fixtures",
            "v5_extents_bitmap_checksums_no_orphans": True, "sha256": digest(path)}


def verify_halt(transcript, start):
    assert 0 <= start <= len(transcript), "invalid HALT transcript boundary"
    complete = bytes(transcript).replace(b"\r", b"").splitlines()
    tail = bytes(transcript[start:]).replace(b"\r", b"").splitlines()
    assert not re.search(rb"panic|canary|dispatch stack overflow",
                         bytes(transcript), re.I), "panic or stack canary failure in serial"
    reports = [line for line in complete if line.startswith(b"smp:") and b"dispatch stack" in line]
    fresh = [line for line in tail if line.startswith(b"smp:") and b"dispatch stack" in line]
    assert len(reports) == len(fresh) == 2 and reports == fresh, "missing, stale or duplicate stack reports"
    assert complete.count(b"minik: halted") == tail.count(b"minik: halted") == 1, "missing or duplicate HALT"
    assert tail[-1] == b"minik: halted", "HALT is not the final serial marker"
    result = []
    for line in fresh:
        match = re.fullmatch(
            rb"smp: CPU (\d+) dispatch stack used=(\d+) budget=(\d+) margin=(\d+)", line)
        assert match, ("malformed stack report", line)
        cpu, used, budget, margin = map(int, match.groups())
        assert budget == 65536 and used + margin == budget, ("invalid stack accounting", line)
        assert margin >= 8192, ("dispatch stack margin below 8 KiB", line)
        assert tail.index(line) < tail.index(b"minik: halted"), "stack report after HALT"
        result.append(dict(cpu=cpu, used=used, budget=budget, margin=margin,
                           serial_line=line.decode("ascii")))
    assert {report["cpu"] for report in result} == {0, 1}, "expected unique CPU0 and CPU1 reports"
    return result


def exercise_editors(guest, monitor, evidence, framer_type, result, wait,
                     memory_snapshots=False):
    keys(monitor, "f11")
    guest.until("fullscreen=true frame complete", timeout=120)
    start = len(guest.transcript)
    keys(monitor, "ret")
    wait("minik> ", start)
    framer = framer_type(gui["terminal_output"], bytes(guest.transcript))
    cursor = len(guest.transcript)

    def observe():
        nonlocal cursor
        read_for(guest, .1)
        framer.feed(guest.transcript[cursor:])
        cursor = len(guest.transcript)

    def complete(interactive=False):
        nonlocal framer
        deadline = time.monotonic() + 120
        while True:
            observe()
            body = (control["editor_exit_output"](framer.active_output())
                    if interactive else framer.poll())
            if body is not None:
                if interactive:
                    framer = framer_type(gui["terminal_output"], bytes(guest.transcript))
                return body
            assert time.monotonic() < deadline, "new actual shell prompt missing"

    def command(value):
        framer.begin(value)
        text(monitor, value + "\r")
        return complete()

    def output(marker):
        deadline = time.monotonic() + 120
        while True:
            observe()
            active = framer.active_output()
            if active is not None and marker in active:
                return active
            ended = framer.poll()
            assert ended is None, ("child exited before required output", marker, ended)
            assert time.monotonic() < deadline, marker

    font = gui["terminal"]["native_font"]()

    def glyphs(name, marker, row=None, caret=None):
        deadline = time.monotonic() + 15
        while True:
            observe()
            image = screenshot(monitor, evidence / (name + ".ppm"))
            assert image[:2] == (1280, 800)
            found = gui["terminal"]["framebuffer_rows"](
                image, marker, font, left=16, top=48, cursor=caret)
            if found and (row is None or row in found):
                return found
            assert time.monotonic() < deadline, (name, marker, found)

    command("terminal cooked")
    assert command("terminal") == "terminal cooked\n"
    if memory_snapshots:
        result["graphical_memory_before_editors"] = command("mem")
    for name in ("nano", "vim", "kilo"):
        result["stage"] = "editor-" + name
        launch = (f"/data/vim -u NONE -i NONE -T ansi /data/{name}-note.txt"
                  if name == "vim" else f"/data/{name} /data/{name}-note.txt")
        framer.begin(launch)
        text(monitor, launch + "\r")
        output("Minik native notes")
        row = 1 if name == "nano" else 0
        initial = glyphs(name + "-opened", "Minik native notes", row, (0, row))
        text(monitor, "iX" if name == "vim" else "X")
        if name == "vim":
            keys(monitor, "esc")
        caret = (0, 0) if name == "vim" else (1, row)
        edited = glyphs(name + "-edited", "XMinik native notes", row, caret)
        if name == "nano":
            keys(monitor, "ctrl", "o")
            output("Write to File:")
            keys(monitor, "ret")
            output("Wrote")
        elif name == "vim":
            text(monitor, ":w\r")
            output("written")
        else:
            keys(monitor, "ctrl", "s")
            output(KILO_SAVED)
        saved = glyphs(name + "-saved", "XMinik native notes", row, caret)
        if name == "vim":
            text(monitor, ":q\r")
        else:
            keys(monitor, "ctrl", "x" if name == "nano" else "q")
        complete(interactive=True)
        readback = command(f"cat /data/{name}-note.txt")
        assert readback == "X" + NOTE, readback
        assert command("terminal") == "terminal cooked\n"
        marker = name + "-returned-to-shell"
        assert command("echo " + marker) == marker + "\n"
        shell_rows = glyphs(name + "-shell-return", marker)
        prompt_rows = glyphs(name + "-shell-prompt", "minik> ")
        result["editors"][name] = {
            "launch": launch, "opened_rows": initial, "edited_rows": edited,
            "saved_rows": saved, "saved_readback_exact": readback,
            "actual_prompt_rows": prompt_rows, "actual_shell_output_rows": shell_rows,
            "mode_scope": "Raw editor keys work and shell cooked setting retained; "
                          "not a direct kernel termios snapshot before shell restoration."}
        if memory_snapshots:
            result["editors"][name]["graphical_memory_after"] = command("mem")
    command("terminal raw")
    assert command("terminal") == "terminal raw\n"


def run(directory, evidence, manifest):
    evidence.mkdir(parents=True, exist_ok=False)
    disk = evidence / "private.img"
    shutil.copyfile(directory / "seed.img", disk)
    framer_type = runpy.run_path(str(directory / "framer.py"))["SerialCommandFramer"]
    result = {"status": "RUNNING", "stage": "quiet-autostart", "cpus": 2, "ram_mib": 128,
              "scale": 1, "manifest_sha256": digest(directory / "manifest.json"),
              "runner_sha256": digest(Path(__file__)), "editors": {},
              "scope": "Independent CLI only, not a replay or acceptance of core/HiDPI/media gates."}
    guest = monitor = None

    def wait(marker, start):
        deadline = time.monotonic() + 120
        while marker.encode() not in guest.transcript[start:]:
            assert time.monotonic() < deadline, marker
            read_for(guest, .1)

    def processes():
        value = guest.command("ps")
        rows = re.findall(r"^(\d+)\s+(\d+)\s+\S+\s+(.+)$", value, re.M)
        assert rows and sum(name.rsplit("/", 1)[-1] == "ps" for _, _, name in rows) == 1, value
        return [(int(pid), int(parent), name) for pid, parent, name in rows
                if name.rsplit("/", 1)[-1] != "ps"]

    try:
        guest = Minik(iso=directory / "boot.iso", disk=disk, cpus=2, network=False,
                      qmp=evidence / "qmp.sock",
                      qemu_args=("-vga", "none", "-device", "VGA,vgamem_mb=32"))
        boot = guest.until("minikwm: ready", timeout=120)
        assert "display: Limine 1280x800 " in boot
        monitor = Monitor(evidence / "qmp.sock")
        start = len(guest.transcript)
        keys(monitor, "f10")
        wait("init: startup exited (0); console recovery /bin/sh", start)
        guest.until("minik> ", timeout=120)
        baseline = free_pages(guest.command("mem"))
        before_processes = processes()
        assert [(parent, name.rsplit("/", 1)[-1]) for _, parent, name in before_processes] == [
            (0, "init"), (1, "sh")], before_processes
        result.update(baseline_after_quiet_autostart_not_cold=baseline,
                      baseline_processes=before_processes)
        result["stage"] = "terminal-open"
        start = len(guest.transcript)
        send(guest, "/data/minikwm --desktop-profile apps --scale 1 --trace")
        wait("minikwm: ready", start)
        keys(monitor, "esc")
        wait("applications: menu=false", start)
        keys(monitor, "meta_l", "8")
        wait("terminal: ready", start)
        wait("grid=80x24", start)
        assert re.search(rb"terminal: ready pid=\d+ grid=80x24", guest.transcript[start:])
        guest.until("minik> ", timeout=120)
        exercise_editors(guest, monitor, evidence, framer_type, result, wait)
        result["stage"] = "reclaim"
        keys(monitor, "f11")
        guest.until("fullscreen=false frame complete", timeout=120)
        start = len(guest.transcript)
        keys(monitor, "f10")
        wait("minikwm: stopped", start)
        guest.until("minik> ", timeout=120)
        reclaimed = free_pages(guest.command("mem"))
        after_processes = processes()
        assert reclaimed == baseline, (baseline, reclaimed)
        assert after_processes == before_processes, (before_processes, after_processes)
        result.update(reclaimed_free_pages=reclaimed, reclaimed_processes=after_processes)
        result["stage"] = "halt"
        halt_start = len(guest.transcript)
        guest.halt()
        result["dispatch_stacks"] = verify_halt(guest.transcript, halt_start)
        result["clean_guest_halt"] = True
    except BaseException as error:
        result.update(status="FAIL", error=f"{type(error).__name__}: {error}")
        if monitor:
            try:
                screenshot(monitor, evidence / "failure.ppm")
            except (OSError, RuntimeError, ValueError, AssertionError) as capture_error:
                result["failure_capture_error"] = f"{type(capture_error).__name__}: {capture_error}"
        (evidence / "failure.json").write_text(json.dumps(result, indent=2) + "\n")
        raise
    finally:
        try:
            (evidence / "serial.log").write_bytes(guest.transcript if guest else b"")
        finally:
            try:
                if monitor:
                    monitor.close()
            finally:
                if guest:
                    guest.close()
    try:
        result["stage"] = "stopped-validation"
        result["stopped_v5"] = verify_disk(disk, manifest)
        assert b"MINIK PANIC" not in guest.transcript and b"user panic:" not in guest.transcript
    except BaseException as error:
        result.update(status="FAIL", error=f"{type(error).__name__}: {error}")
        (evidence / "failure.json").write_text(json.dumps(result, indent=2) + "\n")
        raise
    result.update(status="PASS", stage="complete")
    (evidence / "proof.json").write_text(json.dumps(result, indent=2) + "\n")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--inputs", type=Path, required=True)
    parser.add_argument("--evidence", type=Path)
    parser.add_argument("--run-native", action="store_true",
                        help="Safety latch only, NOT authorization; requires prior parent approval.")
    args = parser.parse_args()
    directory = args.inputs.resolve()
    manifest = validate_inputs(directory)
    if args.run_native:
        assert args.evidence is not None
        run(directory, args.evidence.resolve(), manifest)
    else:
        print("Offline input validation only; no guest started.")


if __name__ == "__main__":
    main()
