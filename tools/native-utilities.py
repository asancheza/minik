#!/usr/bin/env python3
"""Independent utility ELFs, real PS/2 input and private stopped QEMU evidence."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import runpy
import struct
import tempfile

from smoke import Minik, ROOT, free_pages
from minikwm import Monitor, key, mouse, move, provision, screenshot, send, upgrade

read_for = runpy.run_path(str(ROOT / "tools/boot-choice.py"))["read_for"]


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def boot(guest, socket):
    read_for(guest, 0.5)
    if guest.process.poll() is not None:
        raise AssertionError(guest.transcript.decode(errors="replace"))
    monitor = Monitor(socket)
    read_for(guest, 6)
    key(monitor, "down")
    key(monitor, "ret")
    guest.until("minik> ", timeout=120)
    return monitor


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--iso", type=Path, required=True)
    p.add_argument("--out", type=Path, required=True)
    p.add_argument("--evidence", type=Path, required=True)
    p.add_argument("--app", choices=("disk-utility", "text-editor", "app-monitor"), required=True)
    p.add_argument("--cpus", type=int, choices=(2, 4), default=2)
    p.add_argument("--scale", type=int, choices=(1, 2), default=1)
    p.add_argument("--dark", action="store_true")
    p.add_argument("--readonly", action="store_true")
    a = p.parse_args()
    a.evidence.mkdir(parents=True, exist_ok=True)
    root = Path(tempfile.mkdtemp(prefix=a.app + "-", dir=a.evidence)).resolve()
    blank, disk = root / "blank.img", root / "utilities.img"
    provision(blank)
    qargs = ("-vga", "std", "-global", "VGA.vgamem_mb=32")
    g = Minik(iso=a.iso, disk=blank, network=False, cpus=a.cpus,
              qmp=root / "format.sock", qemu_args=qargs)
    q = None
    try:
        q = boot(g, root / "format.sock")
        g.halt()
    finally:
        if q:
            q.socket.close()
        (root / "format.log").write_bytes(g.transcript)
        g.close()
    fixtures = {
        "document.txt": b"Native Minik text editor\nA real plain-text file.\n",
        "example.rs": b"// Original Minik example\npub fn answer() -> u32 {\n    let value = 42;\n    value\n}\n",
        "utf8.txt": "Original UTF-8: café 日本語\n".encode(),
        "invalid.txt": b"preserve\xfforiginal",
        "oversize.txt": b"O" * 8193,
        "desktop.prefs": b"MDP2" + bytes((not a.dark, 0, 1, 10)),
    }
    additions = [
        f"/data/minikwm={a.out / 'minikwm'}",
        f"/data/gui-probe={a.out / a.app}",
        f"/data/utility-storage-proof={a.out / 'utility-storage-proof'}",
        f"/data/mono-large.bin={ROOT / 'apps/assets/mono-large.bin'}",
        f"/data/inter-gray-32.bin={ROOT / 'apps/assets/inter-gray-32.bin'}",
    ]
    for name, data in fixtures.items():
        target = root / name
        target.write_bytes(data)
        additions.append(f"/data/{name}={target}")
    for name in ("minikwm", a.app, "utility-storage-proof"):
        assert (a.out / name).stat().st_size <= 1048576
    upgrade(blank, disk, version=4, additions=additions)
    before = digest(disk)
    g = Minik(iso=a.iso, disk=disk, network=False, cpus=a.cpus,
              qmp=root / "qmp.sock", qemu_args=qargs,
              disk_options=",readonly=on" if a.readonly else "")
    q = None
    result = {"app": a.app, "cpus": a.cpus, "scale": a.scale,
              "ram_mib": 128, "readonly": a.readonly, "dark": a.dark,
              "host_sha256": digest(a.out / "minikwm"),
              "client_sha256": digest(a.out / a.app), "iso_sha256": digest(a.iso)}
    position = [640, 400]

    def point(x, y):
        move(q, (x - position[0]) * a.scale, (y - position[1]) * a.scale)
        position[:] = x, y

    def click(x, y):
        point(x, y)
        mouse(q, button=True)
        mouse(q, button=False)

    def combo(*codes):
        q.command("send-key", {"keys": [{"type": "qcode", "data": c} for c in codes], "hold-time": 40})
        read_for(g, 0.3)

    def text(value):
        for char in value:
            if char.isupper():
                combo("shift", char.lower())
            else:
                key(q, {" ": "spc", "/": "slash", ".": "dot", "-": "minus"}.get(char, char))

    def image(name):
        read_for(g, 0.8)
        captured = screenshot(q, root / (name + ".ppm"))
        assert captured[:2] == (1280 * a.scale, 800 * a.scale), captured[:2]
        return captured

    def frame_ready():
        g.until("gui: frame pid=", timeout=120)
        g.until("minikwm: repaint complete", timeout=120)

    def start():
        profile = " --desktop-profile" if a.scale == 2 else ""
        send(g, f"/data/minikwm --trace --scale {a.scale}{profile} --gui probe")
        g.until("(ESC exits)", timeout=120)
        g.until("utilities:", timeout=120)
        frame_ready()
        read_for(g, 0.8)

    def open_file(path, marker):
        key(q, "esc")
        combo("ctrl", "o")
        text(path)
        key(q, "ret")
        g.until(marker, timeout=120)
        frame_ready()
        image("editor-" + path.rsplit("/", 1)[-1].replace(".", "-"))

    try:
        q = boot(g, root / "qmp.sock")
        if not a.readonly and a.app == "text-editor":
            response = g.command("/data/utility-storage-proof", timeout=120)
            assert "metadata/conflict/new-collision PASS" in response, response
        baseline = free_pages(g.command("mem"))
        start()
        image("01-initial-native-client")
        # Exercise existing host drag/resize rather than add a host/framework hook.
        point(600, 116)
        mouse(q, button=True)
        move(q, -300 * a.scale, 0)
        position[0] -= 300
        mouse(q, button=False)
        point(495, 610)
        mouse(q, button=True)
        move(q, 590 * a.scale, 140 * a.scale)
        position[0] += 590
        position[1] += 140
        mouse(q, button=False)
        g.until("view=950x620", timeout=120)
        g.until("gui: frame pid=", timeout=120)
        g.until("minikwm: repaint complete", timeout=120)
        wide = image("02-native-wide-window")
        transcript = g.transcript.decode(errors="replace")
        assert f"scale={a.scale} light={str(not a.dark).lower()}" in transcript, transcript[-4000:]
        if a.app == "text-editor":
            if a.readonly:
                assert "editable=false" in transcript
                key(q, "x")
                combo("ctrl", "s")
                g.until("Saving disabled", timeout=120)
                image("03-readonly-original-retained")
            else:
                key(q, "x")
                combo("ctrl", "s")
                g.until("text-editor: saved /data/document.txt", timeout=120)
                frame_ready()
                image("03-real-save")
                open_file("/data/example.rs", "opened /data/example.rs")
                key(q, "z")
                key(q, "f10")
                g.until("close waiting; draft retained", timeout=120)
                frame_ready()
                read_for(g, 4)
                guarded = image("04-unsaved-guard-over-3s")
                key(q, "c")
                g.until("close cancelled; draft retained", timeout=120)
                frame_ready()
                cancelled = image("05-cancel-retains-model")
                def dialog_pixels(captured):
                    width, _, pixels = captured
                    return b"".join(
                        pixels[(y * width + 370 * a.scale) * 3:(y * width + 700 * a.scale) * 3]
                        for y in range(380 * a.scale, 430 * a.scale))
                assert dialog_pixels(guarded) != dialog_pixels(cancelled), "Cancel must remove the real dialog pixels"
                combo("ctrl", "q")
                key(q, "d")
                g.until("status=0 closing=true", timeout=120)
                image("06-discard-only-draft")
                key(q, "f7")
                key(q, "3")
                g.until("generation=2", timeout=120)
                g.until("opened /data/document.txt", timeout=120)
                frame_ready()
                image("07-reopened-saved-file")
                open_file("/data/invalid.txt", "Invalid UTF-8")
                open_file("/data/oversize.txt", "Open failed; original file unchanged")
                open_file("/data/utility-proof.txt", "Read-only file or volume")
                key(q, "x")
                combo("ctrl", "s")
                g.until("Saving disabled", timeout=120)
                open_file("/data/utf8.txt", "ASCII renderer: escaped read-only preview")
                key(q, "end")
                key(q, "left")
                key(q, "right")
                key(q, "x")
                combo("ctrl", "s")
                g.until("Saving disabled", timeout=120)
                image("08-utf8-original-preserved")
        elif a.app == "app-monitor":
            read_for(g, 3)
            graph = image("03-actual-idle-samples")
            assert graph[2] != wide[2], "Measured idle samples must change native graph/table pixels"
            text("minikwm")
            g.until("query=minikwm", timeout=120)
            image("04-real-search")
            assert "query=minikwm" in g.transcript.decode(errors="replace")
            key(q, "tab")
            g.until("sort=1", timeout=120)
            image("05-real-sort")
            combo("ctrl", "l")
            click(170, 316)
            image("06-memory-category")
        else:
            key(q, "r")
            image("03-real-refresh")
            assert "entries=" in g.transcript.decode(errors="replace")
        key(q, "f10")
        g.until("minik> ", timeout=120)
        assert free_pages(g.command("mem")) == baseline
        text_log = g.transcript.decode(errors="replace")
        assert not any(marker in text_log for marker in ("MINIK PANIC", "user panic:", "rejected frame", "fault 14"))
        spawned = re.findall(r"gui: spawned pid=(\d+)", text_log)
        owned = [(int(pid), int(count)) for pid, count in re.findall(r"process193 pid=(\d+) owned=(\d+)", text_log)]
        client_owned = [count for pid, count in owned if str(pid) in spawned]
        assert client_owned and max(client_owned) <= 512, owned
        result.update(exact_reclaim=True, actual_process193_client_owned=max(client_owned))
        g.halt()
        assert g.process.poll() == 33
    finally:
        if q:
            q.socket.close()
        (root / "serial.log").write_bytes(g.transcript)
        g.close()
    result["disk_sha256"] = digest(disk)
    format_tools = runpy.run_path(str(ROOT / "tools/upgrade-image.py"))
    stopped = disk.read_bytes()
    nodes = format_tools["validate_image"](stopped)
    payloads = {}
    attributes = {}
    for index, node in enumerate(nodes):
        if node is not None and node[0] == 1:
            length = struct.unpack_from("<I", stopped, 512 + index * 64 + 4)[0]
            offset = format_tools["METADATA"] + index * format_tools["LARGE_CAPACITY"]
            name = node[3].decode()
            payloads[name] = stopped[offset:offset + length]
            attributes[name] = struct.unpack_from("<3I", stopped, format_tools["DATA"] + index * 16)
    for name, original in fixtures.items():
        expected = b"x" + original if name == "document.txt" and a.app == "text-editor" and not a.readonly else original
        assert payloads["/data/" + name] == expected, name
    if a.app == "text-editor" and not a.readonly:
        assert payloads["/data/utility-proof.txt"] == b"external"
        assert attributes["/data/utility-proof.txt"] == (0, 0, 0o400)
        assert attributes["/data/document.txt"] == (0, 0, 0o755)
        assert not any(name.endswith(".pending") for name in payloads)
    result["stopped_files_and_attributes_verified"] = True
    if a.readonly or a.app == "disk-utility":
        assert result["disk_sha256"] == before
        result["disk_unchanged"] = True
    if a.app == "text-editor" and not a.readonly:
        g = Minik(iso=a.iso, disk=disk, network=False, cpus=a.cpus,
                  qmp=root / "reboot.sock", qemu_args=qargs)
        q = None
        try:
            q = boot(g, root / "reboot.sock")
            fresh_baseline = free_pages(g.command("mem"))
            start()
            expected_hash = format_tools["checksum"](b"x" + fixtures["document.txt"])
            assert f"hash={expected_hash:016x}" in g.transcript.decode(errors="replace")
            image("09-persisted-after-fresh-boot")
            key(q, "f10")
            g.until("minik> ", timeout=120)
            assert free_pages(g.command("mem")) == fresh_baseline
            g.halt()
            result["fresh_boot_persistence_and_reclaim"] = True
        finally:
            if q:
                q.socket.close()
            (root / "reboot.log").write_bytes(g.transcript)
            g.close()
    result["png_sha256"] = {f.name: digest(f) for f in sorted(root.glob("*.png"))}
    (root / "results.json").write_text(json.dumps(result, indent=2))
    print(json.dumps({"evidence": str(root), **result}, indent=2))


if __name__ == "__main__":
    main()
