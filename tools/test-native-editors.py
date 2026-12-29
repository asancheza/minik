#!/usr/bin/env python3
"""Offline runner/oracle preflight using retained real evidence, never a guest."""
import argparse
import ast
import hashlib
import importlib.util
import json
from pathlib import Path
import re
import runpy
import socket
import subprocess
import tempfile


def forbidden(*args, **kwargs):
    raise AssertionError("offline preflight must not start a process or socket")


class NoSocket(socket.socket):
    def __new__(cls, *args, **kwargs):
        forbidden()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--framer", type=Path, required=True)
    parser.add_argument("--negative-serial", type=Path, required=True)
    parser.add_argument("--terminal-ppm", type=Path, required=True)
    parser.add_argument("--blank", type=Path, required=True,
                        help="Stopped legacy blank read only; offline V5 fixture creation.")
    parser.add_argument("--kilo-source", type=Path, required=True,
                        help="Actual prepared Kilo C source used by the rebuilt executable.")
    parser.add_argument("--inputs", type=Path, help="Also validate an actual sealed ALL_THREE capsule.")
    args = parser.parse_args()
    subprocess.Popen = forbidden
    socket.socket = NoSocket
    path = Path(__file__).with_name("native-editors.py")
    spec = importlib.util.spec_from_file_location("native_editor_preflight", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    reports = (b"smp: CPU 0 dispatch stack used=57344 budget=65536 margin=8192\n"
               b"smp: CPU 1 dispatch stack used=4096 budget=65536 margin=61440\n")
    halt = b"halt\n" + reports + b"minik: halted"
    measured = module.verify_halt(halt, 0)
    assert [(row["cpu"], row["margin"]) for row in measured] == [(0, 8192), (1, 61440)]
    invalid_halts = [
        (halt.replace(b"CPU 1", b"CPU 0"), 0),
        (halt.replace(b"CPU 1", b"CPU 2"), 0),
        (halt.replace(b"budget=65536", b"budget=65535"), 0),
        (halt.replace(b"used=57344", b"used=57343"), 0),
        (halt.replace(b"used=57344", b"used=57345").replace(b"margin=8192", b"margin=8191"), 0),
        (halt.replace(b"used=57344", b"used=-1"), 0),
        (halt.replace(b"margin=8192", b"margin=8192 garbage"), 0),
        (halt.replace(reports.splitlines(keepends=True)[1], b""), 0),
        (reports + halt, 0),
        (reports + b"minik: halted", len(reports)),
        (halt.replace(b"minik: halted", b""), 0),
        (halt + b"\nminik: halted", 0),
        (b"minik: halted\n" + reports, 0),
        (halt + b"\ntrailing output", 0),
        (b"MINIK PANIC: dispatch stack margin below 8 KiB\n" + halt, 0),
        (b"user panic:\n" + halt, 0),
        (b"dispatch stack canary corrupted\n" + halt, 0),
        (b"CPU 0 dispatch stack overflow\n" + halt, 0),
    ]
    for transcript, start in invalid_halts:
        try:
            module.verify_halt(transcript, start)
        except AssertionError:
            pass
        else:
            raise AssertionError(("invalid HALT accepted", transcript, start))
    assert len(module.gui["terminal"]["native_font"]()) == 95
    kilo = args.kilo_source.read_text()
    save = kilo[kilo.index("int editorSave(void)"):kilo.index("writeerr:", kilo.index("int editorSave(void)"))]
    saved = re.findall(r'editorSetStatusMessage\("%d ([^"]+)", len\);', save)
    assert saved == [module.KILO_SAVED], (saved, module.KILO_SAVED)
    assert hashlib.sha256(args.framer.read_bytes()).hexdigest() == module.FRAMER
    framer_type = runpy.run_path(str(args.framer))["SerialCommandFramer"]
    cleaner = module.gui["terminal_output"]
    launch = "/data/nano /data/nano-note.txt"
    framer = framer_type(cleaner, b"minik> old-command\r\nold-output\r\nminik> ")
    framer.begin(launch)
    assert framer.active_output() is None and framer.poll() is None
    framer.feed(launch.encode() + b"\r\nreal child\x1b[0m")
    assert framer.poll() is None
    assert module.control["editor_exit_output"](framer.active_output()) is None
    framer.feed(b"minik> ")
    assert module.control["editor_exit_output"](framer.active_output()) == "real child\x1b[0m"
    try:
        module.control["editor_exit_output"]("old minik> \x1b[Hminik> ")
    except AssertionError:
        pass
    else:
        raise AssertionError("duplicate/historical editor prompt accepted")
    actual = framer_type(cleaner)
    actual.begin(launch)
    actual.feed(args.negative_serial.read_bytes())
    failure = actual.poll()
    assert failure is not None
    assert "ANSI size reply required): Would block" in failure and "sh: exit status 1" in failure

    raw = args.terminal_ppm.read_bytes()
    header = re.match(rb"P6\s+(\d+)\s+(\d+)\s+255\s", raw)
    assert header
    width, height = map(int, header.groups())
    body = raw[header.end():]
    assert len(body) == width * height * 3 and (width, height) == (1280, 800)
    font = module.gui["terminal"]["native_font"]()
    rows = module.gui["terminal"]["framebuffer_rows"](
        (width, height, body), "focus-input-still-live", font)
    assert rows, "retained real glyphs not recognized"
    assert not module.gui["terminal"]["framebuffer_rows"](
        (width, height, bytes(len(body))), "focus-input-still-live", font), "blank pixels accepted"
    assert not module.gui["terminal"]["framebuffer_rows"](
        (width, height, body), "focus-input-still-dead", font), "wrong text accepted"
    assert not module.gui["terminal"]["framebuffer_rows"](
        (width, height, body), "focus-input-still-live", font, left=161), "wrong region accepted"
    with tempfile.TemporaryDirectory() as temporary:
        directory = Path(temporary)
        (directory / "manifest.json").write_text(json.dumps({
            "status": "WAITING_FOR_REBUILT_VIM_NO_GUEST_AUTHORIZATION",
            "editors": {"nano": {}, "kilo": {}}}))
        try:
            module.validate_inputs(directory)
        except AssertionError:
            pass
        else:
            raise AssertionError("two-editor/incomplete Vim input accepted")
        for unchanged in ("nano", "vim", "kilo"):
            editors = {
                name: {"rebuilt_with_pty_helper": True, "platform_sha256": module.PLATFORM,
                       "sha256": "f" * 64}
                for name in ("nano", "vim", "kilo")
            }
            editors[unchanged]["sha256"] = module.OLD_EDITORS[unchanged]
            (directory / "manifest.json").write_text(json.dumps({
                "status": "OFFLINE_SEALED_ALL_THREE_REBUILT_NOT_NATIVE_ACCEPTANCE",
                "editors": editors,
            }))
            try:
                module.validate_inputs(directory)
            except AssertionError as error:
                assert "unchanged old editor" in str(error), error
            else:
                raise AssertionError("unchanged %s labeled rebuilt" % unchanged)
        original_blank = hashlib.sha256(args.blank.read_bytes()).hexdigest()
        additions = []
        expected = {}
        for name in ("nano", "vim", "kilo"):
            note = directory / (name + "-note.txt")
            note.write_text("X" + module.NOTE)
            additions.append("/data/" + note.name + "=" + str(note))
            expected["/data/" + note.name] = hashlib.sha256(module.NOTE.encode()).hexdigest()
        disk = directory / "seed.img"
        upgrade = runpy.run_path(str(path.with_name("upgrade-image.py")))["upgrade"]
        upgrade(args.blank, disk, version=5, additions=additions)
        assert module.verify_disk(disk, {"disk_files_sha256": expected})["files"] == 3
        expected["/data/unexpected"] = "0" * 64
        try:
            module.verify_disk(disk, {"disk_files_sha256": expected})
        except AssertionError:
            pass
        else:
            raise AssertionError("missing expected disk payload accepted")
        assert hashlib.sha256(args.blank.read_bytes()).hexdigest() == original_blank
        (directory / "framer.py").write_bytes(args.framer.read_bytes())
        original_constructor = module.Minik
        module.Minik = forbidden
        evidence = directory / "constructor-failure"
        try:
            module.run(directory, evidence, {})
        except AssertionError as error:
            assert "offline preflight" in str(error), error
        else:
            raise AssertionError("forbidden constructor did not fail")
        finally:
            module.Minik = original_constructor
        failed = json.loads((evidence / "failure.json").read_text())
        assert failed["status"] == "FAIL" and "offline preflight" in failed["error"]
        assert (evidence / "serial.log").read_bytes() == b""
        assert not (evidence / "proof.json").exists()
    source = ast.parse(path.read_text())
    calls = [node for node in ast.walk(source) if isinstance(node, ast.Call)]
    assert sum(isinstance(node.func, ast.Name) and node.func.id == "Minik" for node in calls) == 1
    assert not any(isinstance(node.func, ast.Name) and node.func.id in ("provision", "upgrade")
                   for node in calls), "runner contains a formatter or extra guest path"
    if args.inputs:
        manifest = module.validate_inputs(args.inputs.resolve())
        assert module.verify_disk(args.inputs / "seed.img", manifest, edited=False)["files"] == 67
        previous = args.inputs / "provenance/cli-auth1-failure/serial.log"
        try:
            module.verify_halt(previous.read_bytes(), 0)
        except AssertionError as error:
            assert "panic or stack canary failure" in str(error), error
        else:
            raise AssertionError("actual prior native stack panic accepted as clean HALT")
        print("Actual previous native stack panic rejected by HALT oracle.")
        print("ALL_THREE capsule/source/atlas and exact original67-file V5 seed validated offline.")
    print("PASS: actual transitive imports/font, full-context framer and ANSI exit boundaries; "
          "real Nano failure remains failure; retained real glyphs accepted and blank rejected; "
          "incomplete Vim and each unchanged old ELF labeled rebuilt blocked; "
          "actual stopped V5 saved-note/exact-inventory guards; "
          "Kilo save marker matches actual prepared production C source; "
          "constructor-failure recording; exactly one constructor/no formatter path. "
          "Synthetic HALT oracle positive and18negative cases. "
          "No process/socket/guest started, no native editor PASS.")


if __name__ == "__main__":
    main()
