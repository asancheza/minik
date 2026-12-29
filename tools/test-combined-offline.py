#!/usr/bin/env python3
"""Offline combined-controller preparation only. Never starts a guest or process."""
import argparse
import array
import ast
import copy
import json
from pathlib import Path
import re
import runpy
import socket
import struct
import subprocess
import sys
import tempfile
import textwrap
from types import SimpleNamespace

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
attempts = dict(process=0, socket=0, real_constructor=0)


def forbidden(kind):
    def reject(*args, **kwargs):
        attempts[kind] += 1
        raise AssertionError("offline preparation forbids " + kind)
    return reject


class NoSocket(socket.socket):
    def __new__(cls, *args, **kwargs):
        return forbidden("socket")()


def dump(node):
    return ast.dump(node, include_attributes=False)


def function(tree, name):
    return next(node for node in tree.body if isinstance(node, ast.FunctionDef) and node.name == name)


def preservation(inputs):
    old_native_text = (inputs / "provenance/base-native-editors.py").read_text()
    old_native = ast.parse(old_native_text)
    native = ast.parse((ROOT / "tools/native-editors.py").read_text())
    begin = old_native_text.index('        keys(monitor, "f11")', old_native_text.index("def run("))
    end = old_native_text.index('        result["stage"] = "reclaim"', begin)
    phase = ast.parse(textwrap.dedent(old_native_text[begin:end])).body

    class RemoveMemory(ast.NodeTransformer):
        def visit_If(self, node):
            if isinstance(node.test, ast.Name) and node.test.id == "memory_snapshots":
                return None
            return self.generic_visit(node)

    helper = function(native, "exercise_editors")
    assert dump(helper.args.defaults[0]) == dump(ast.Constant(False))
    stripped = RemoveMemory().visit(copy.deepcopy(helper))
    assert [dump(node) for node in stripped.body] == [dump(node) for node in phase]

    class RestoreExtraction(ast.NodeTransformer):
        def visit_Expr(self, node):
            if (isinstance(node.value, ast.Call) and isinstance(node.value.func, ast.Name)
                    and node.value.func.id == "exercise_editors"):
                assert [dump(arg) for arg in node.value.args] == [
                    dump(ast.Name(id=name, ctx=ast.Load())) for name in
                    ("guest", "monitor", "evidence", "framer_type", "result", "wait")]
                assert not node.value.keywords
                return copy.deepcopy(phase)
            return self.generic_visit(node)

    restored = copy.deepcopy(native)
    restored.body = [node for node in restored.body if not (
        isinstance(node, ast.FunctionDef) and node.name == "exercise_editors")]
    assert dump(RestoreExtraction().visit(restored)) == dump(old_native)
    old_core = ast.parse((inputs / "provenance/base-controller.py").read_text())
    core = ast.parse((ROOT / "tools/control-center.py").read_text())
    for node in old_core.body:
        if isinstance(node, ast.FunctionDef) and node.name != "main":
            assert dump(function(core, node.name)) == dump(node), node.name
    before, after = function(old_core, "main"), function(core, "main")
    for node in before.body:
        if isinstance(node, ast.FunctionDef) and node.name != "combined_editors":
            assert dump(function(after, node.name)) == dump(node), node.name
    old_flow = next(node for node in before.body if isinstance(node, ast.Try))
    new_flow = next(node for node in after.body if isinstance(node, ast.Try))
    additions = ast.parse('''
halt_start = len(guest.transcript)
if cli_checks:
    result["dispatch_stacks"] = cli_checks["verify_halt"](guest.transcript, halt_start)
    result["clean_guest_halt"] = True
wait_since("grid=80x24", start)
assert re.search(rb"terminal: ready pid=\\d+ grid=80x24", guest.transcript[start:])
''').body
    allowed = {dump(node): 0 for node in additions}

    class StripAdditions(ast.NodeTransformer):
        def visit(self, node):
            key = dump(node)
            if key in allowed:
                allowed[key] += 1
                return None
            return super().visit(node)

    normalized = StripAdditions().visit(ast.Module(body=copy.deepcopy(new_flow.body), type_ignores=[]))
    assert set(allowed.values()) == {1}, allowed
    assert [dump(node) for node in normalized.body] == [dump(node) for node in old_flow.body]
    assert [dump(node) for node in new_flow.finalbody] == [dump(node) for node in old_flow.finalbody]
    stopped = [node for node in after.body if isinstance(node, ast.Try)][1]
    old_tail = before.body[before.body.index(old_flow) + 1:]
    assert [dump(node) for node in stopped.body] == [dump(node) for node in old_tail[:3]]
    calls = [node for node in ast.walk(core) if isinstance(node, ast.Call)]
    assert sum(isinstance(node.func, ast.Name) and node.func.id == "Minik" for node in calls) == 1
    assert not any(isinstance(node.func, ast.Name) and node.func.id in ("provision", "upgrade")
                   for node in calls)
    return before, after


def core_oracles(module, inputs, main):
    helper = function(main, "menu_execute")
    for disabled in (False, True):
        guest = SimpleNamespace(transcript=bytearray())
        state = SimpleNamespace(group=None, events=[])

        def keys(monitor, key):
            state.events.append(key)
            if key == "f2":
                state.group = 0
            elif key == "right":
                state.group += 1
            elif key == "ret" and not disabled:
                state.group = None
            value = "None" if state.group is None else f"Some({state.group})"
            guest.transcript.extend(f"menu: open={value}\nminikwm: repaint complete\n".encode())

        def wait_since(marker, start):
            assert marker.encode() in guest.transcript[start:]

        environment = dict(guest=guest, keys=keys, monitor=None, wait_since=wait_since)
        exec(compile(ast.Module(body=[helper], type_ignores=[]), "<actual-menu-helper>", "exec"),
             environment)
        environment["menu_execute"](2, 2, disabled=disabled)
        assert state.events == ["f2", "right", "right", "down", "down", "ret"]
        assert state.group == (2 if disabled else None)
    trace = (b"edit=true status=ENTER: FETCH\nmenu: open=Some(0) app=Browser\n"
             b"menu: open=Some(2) app=Browser\nmenu: open=Some(2) app=Browser\n")
    module["assert_disabled_reload_interval"](trace)
    for invalid in (trace + b"browser: starting owned worker\n",
                    trace + b"menu: open=None app=Browser\n", trace.replace(b"edit=true", b"edit=false")):
        try:
            module["assert_disabled_reload_interval"](invalid)
        except AssertionError:
            pass
        else:
            raise AssertionError("invalid disabled Reload interval accepted")
    samples, ranges = array.array("h"), []
    for peak in (24000, 12000, 0, 0, 6000, 24000):
        begin = 44 + len(samples) * 2
        samples.extend([peak] * 20000)
        ranges.append((begin, 44 + len(samples) * 2))
    assert module["master_peaks"](samples, ranges) == [24000, 12000, 0, 0, 6000, 24000]
    samples[100000:120000] = array.array("h", [0] * 20000)
    try:
        module["master_peaks"](samples, ranges)
    except AssertionError:
        pass
    else:
        raise AssertionError("missing restored volume phase accepted")
    text = (ROOT / "apps/src/wm.rs").read_text()
    apps = re.findall(r"App::(\w+)", re.search(r"pub const APPS[^=]+=\s*\[(.*?)\];", text, re.S)[1])
    assert len(apps) == len(set(apps)) == 22
    assert {name: apps.index(name) for name in ("Browser", "Video", "Music", "Office", "Preview")} == {
        "Browser": 2, "Video": 3, "Music": 8, "Office": 16, "Preview": 21}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--inputs", type=Path, required=True)
    args = parser.parse_args()
    inputs = args.inputs.resolve()
    subprocess.Popen, socket.socket = forbidden("process"), NoSocket
    import smoke
    smoke.Minik.__init__ = forbidden("real_constructor")
    native = runpy.run_path(str(ROOT / "tools/native-editors.py"))
    core = runpy.run_path(str(ROOT / "tools/control-center.py"))
    manifest = native["validate_inputs"](inputs)
    assert manifest["combined_preparation"]["full_controller_required"] is True
    assert native["verify_disk"](inputs / "seed.img", manifest, edited=False)["files"] == 68
    old_seed = json.loads((inputs / "provenance/base-seed.json").read_text())
    expected = manifest["disk_files_sha256"]
    assert set(expected) == set(old_seed["expected_files_sha256"])
    assert sorted(key for key in expected if expected[key] != old_seed["expected_files_sha256"][key]) == [
        "/data/kilo", "/data/nano", "/data/vim"]
    _, current_main = preservation(inputs)
    core_oracles(core, inputs, current_main)
    runpy.run_path(str(ROOT / "tools/preview-native.py"))
    argv = sys.argv
    sys.argv = [str(ROOT / "tools/test-native-editors.py"),
                "--framer", str(inputs / "framer.py"), "--negative-serial", str(inputs / "retained/serial.log"),
                "--terminal-ppm", str(inputs / "retained/09-terminal-input-output.ppm"),
                "--blank", str(inputs / "provenance/original-legacy-blank.img"),
                "--kilo-source", str(inputs / "provenance/editor-owner/build/editors/kilo.c")]
    try:
        runpy.run_path(str(ROOT / "tools/test-native-editors.py"), run_name="__main__")
    finally:
        sys.argv = argv
        subprocess.Popen, socket.socket = forbidden("process"), NoSocket
    for name in ("qualified-cli-serial.log", "cli-auth1-failure/serial.log"):
        serial = (inputs / "provenance" / name).read_bytes()
        if name.startswith("qualified"):
            start = serial.index(b"smp: CPU 0 dispatch stack")
            assert {row["cpu"] for row in native["verify_halt"](serial, start)} == {0, 1}
        else:
            try:
                native["verify_halt"](serial, 0)
            except AssertionError:
                pass
            else:
                raise AssertionError("actual previous native panic accepted")
    seal = json.loads((inputs / "seed.json").read_text())
    upgrade = runpy.run_path(str(ROOT / "tools/upgrade-image.py"))["upgrade"]
    with tempfile.TemporaryDirectory() as temporary:
        directory = Path(temporary)
        header, payload = b"MDOC" + struct.pack("<HHI", 2, 0, 5), b"hello" + bytes(5)
        checksum = 0x811c9dc5
        for byte in header + payload:
            checksum = ((checksum ^ byte) * 0x1000193) & 0xffffffff
        doc = directory / "document.mdoc"
        doc.write_bytes(header + struct.pack("<I", checksum) + payload)
        for edited in ([], ["nano", "vim", "kilo"]):
            additions = []
            for destination in expected:
                source = inputs / "payloads" / destination.removeprefix("/data/")
                if destination.endswith("-note.txt") and edited:
                    source = directory / Path(destination).name
                    source.write_text("X" + native["NOTE"])
                additions.append(destination + "=" + str(source))
            disk = directory / ("edited.img" if edited else "original.img")
            upgrade(inputs / "provenance/original-legacy-blank.img", disk, version=5,
                    additions=additions + ["/data/document.mdoc=" + str(doc)])
            assert core["verify_combined_disk"](disk, seal, edited)["files_verified"] == 69
            try:
                core["verify_combined_disk"](disk, seal, [] if edited else ["nano"])
            except AssertionError:
                pass
            else:
                raise AssertionError("incorrect saved-note state accepted")
    assert attempts == dict(process=0, socket=0, real_constructor=0), attempts
    print(json.dumps(dict(status="OFFLINE_PREFLIGHT_PASS_NOT_NATIVE_ACCEPTANCE", forbidden_attempts=attempts,
                          core_trace_body_preserved=True, tested_cli_phase_ast_identical=True,
                          actual_seed_files=68, synthetic_stopped_files=69,
                          menu_transport="stubbed only; not native proof",
                          native_guest_authorized=0, native_guest_started=0), indent=2))


if __name__ == "__main__":
    main()
