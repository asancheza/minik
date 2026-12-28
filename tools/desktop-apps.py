#!/usr/bin/env python3
"""Private native Files/Settings/HiDPI proof; never opens a live disk."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import runpy
import subprocess
import tempfile
import time

from smoke import Minik, ROOT, contains, free_pages
from minikwm import Monitor, key, mouse, move, screenshot, pixel, send

provision = runpy.run_path(str(ROOT / "tools/disk-image.py"))["provision"]
upgrade = runpy.run_path(str(ROOT / "tools/upgrade-image.py"))["upgrade"]


def text(qmp, value):
    codes = {"/": "slash", ".": "dot", "-": "minus", " ": "spc"}
    for char in value:
        key(qmp, codes.get(char, char))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", type=Path, required=True)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--evidence", type=Path, required=True)
    parser.add_argument("--scale", type=int, choices=(1, 2), default=1)
    parser.add_argument("--cpus", type=int, choices=(2, 4), default=2)
    parser.add_argument("--trash", action="store_true")
    parser.add_argument("--hidden-keys", action="store_true")
    parser.add_argument("--trash-unavailable", choices=("v5", "readonly"))
    args = parser.parse_args()
    args.evidence.mkdir(parents=True, exist_ok=True)
    root = Path(tempfile.mkdtemp(prefix="desktop-", dir=args.evidence)).resolve()
    blank, disk = root / "blank.img", root / "desktop.img"
    provision(blank)
    guest = Minik(iso=args.iso, disk=blank, network=False, cpus=args.cpus)
    try:
        guest.until("minik> ")
        guest.halt()
    finally:
        (root / "format.log").write_bytes(guest.transcript)
        guest.close()
    binary = root / "minikwm"
    subprocess.run(["x86_64-linux-gnu-objcopy", "--strip-all", args.binary, binary], check=True)
    source = root / "note.txt"
    source.write_text("Real Files native copy/move/preview fixture.\n")
    additions = [f"/data/minikwm={binary}", f"/data/work/note.txt={source}",
                 f"/data/INTER-LICENSE={ROOT / 'apps/assets/INTER-LICENSE'}",
                 f"/data/DEJAVU-LICENSE={ROOT / 'apps/assets/DEJAVU-LICENSE'}",
                 f"/data/UI-ASSETS-NOTICE={ROOT / 'apps/assets/NOTICE.md'}"]
    if not args.trash or args.scale == 2:
        additions.extend([
            f"/data/mono-large.bin={ROOT / 'apps/assets/mono-large.bin'}",
            f"/data/inter-gray-32.bin={ROOT / 'apps/assets/inter-gray-32.bin'}",
            f"/data/dusk.mwp={ROOT / 'apps/assets/dusk-2560.mwp'}",
        ])
    upgrade(blank, disk, version=5 if args.trash_unavailable == "v5" else 4, additions=additions)
    def disk_hash():
        digest = hashlib.sha256()
        with disk.open("rb") as data:
            for chunk in iter(lambda: data.read(1024 * 1024), b""):
                digest.update(chunk)
        return digest.hexdigest()
    before_hash = disk_hash() if args.trash_unavailable else None
    # Standard VGA's explicit 32MiB VRAM, not VirtIO's fixed legacy 8MiB.
    original = subprocess.Popen
    def launch(command, **kwargs):
        if command[0] == "qemu-system-x86_64":
            command = command[:1] + ["-vga", "std", "-global", "VGA.vgamem_mb=32"] + command[1:]
        return original(command, **kwargs)
    subprocess.Popen = launch
    guest = Minik(iso=args.iso, disk=disk, network=False, cpus=args.cpus, qmp=root / "qmp.sock",
                  disk_options=",readonly=on" if args.trash_unavailable == "readonly" else "")
    qmp = None
    result = {}
    profile = " --desktop-profile --wallpaper /data/dusk.mwp" if args.scale == 2 else ""
    command = f"/data/minikwm --trace --scale {args.scale}{profile}"
    try:
        guest.until("minik> ")
        baseline = free_pages(guest.command("mem"))
        if args.hidden_keys:
            original_node = int(re.search(r"node=(\d+)",
                guest.command("control stat /data/work/note.txt"))[1])
        qmp = Monitor(root / "qmp.sock")
        send(guest, command + " files")
        ready = guest.until("(ESC exits)", timeout=120)
        dimensions = re.search(r"ready (\d+)x(\d+) focus=1 pointer=(\d+),(\d+)", ready)
        assert dimensions, ready
        width, height, x, y = map(int, dimensions.groups())
        if args.scale == 2:
            assert (width, height) == (2560, 1600), ready
            contains(ready, "scale=2 logical=1280x800 native-font=32px")
        result["physical"] = [width, height]
        result["scale"] = args.scale
        initial = screenshot(qmp, root / "01-files.ppm")
        assert initial[:2] == (width, height)
        if args.trash_unavailable:
            key(qmp, "g")
            expected = "MinikFS version" if args.trash_unavailable == "v5" else "read-only"
            guest.until(expected, timeout=120)
            screenshot(qmp, root / "trash-explicit-unavailable.ppm")
            key(qmp, "f10")
            guest.until("minik> ", timeout=120)
            assert free_pages(guest.command("mem")) == baseline
            guest.halt()
            assert disk_hash() == before_hash, "unsupported Trash must not mutate even metadata"
            result.update(trash_unavailable=args.trash_unavailable, disk_sha256=before_hash,
                          cpus=args.cpus, cleanup="exact native resources and byte-identical disk")
            (root / "results.json").write_text(json.dumps(result, indent=2))
            print(json.dumps({"evidence": str(root), **result}, indent=2))
            return
        if args.hidden_keys:
            def show_desktop():
                key(qmp, "f2")
                guest.until("menu: open=Some(0)", timeout=120)
                guest.until("minikwm: repaint complete", timeout=120)
                for group in range(1, 5):
                    key(qmp, "right")
                    guest.until(f"menu: open=Some({group})", timeout=120)
                    guest.until("minikwm: repaint complete", timeout=120)
                for _ in range(2):
                    key(qmp, "down")
                    guest.until("menu: open=Some(4)", timeout=120)
                    guest.until("minikwm: repaint complete", timeout=120)
                key(qmp, "ret")
                guest.until("menu: open=None", timeout=120)
                guest.until("minikwm: repaint complete", timeout=120)

            def files_dock():
                mouse(qmp, button=True)
                mouse(qmp, button=False)
                guest.until("applications: opened Files existing=true", timeout=120)
                guest.until("minikwm: repaint complete", timeout=120)

            def sample(image, x, y):
                return pixel(image, x * args.scale, y * args.scale)

            key(qmp, "slash")
            text(qmp, "/data/work")
            key(qmp, "ret")
            guest.until("minikwm: repaint complete", timeout=120)
            visible = screenshot(qmp, root / "hidden-keys-visible-files.ppm")
            header = sample(visible, 1000, 120)
            selected = sample(visible, 1000, 230)
            show_desktop()
            move(qmp, (406 - 640) * args.scale, (708 - 400) * args.scale)
            files_dock()
            # Only Files is visible now, so Show Desktop leaves hidden Files active.
            show_desktop()
            hidden = screenshot(qmp, root / "hidden-keys-desktop.ppm")
            assert sample(hidden, 1000, 120) != header
            key(qmp, "t")
            key(qmp, "ret")
            files_dock()
            reopened = screenshot(qmp, root / "hidden-keys-dock-reopened.ppm")
            assert sample(reopened, 1000, 120) == header
            assert sample(reopened, 1000, 230) == selected
            key(qmp, "f10")
            stopped = guest.until("minik> ", timeout=120)
            assert "trash: moved" not in stopped, stopped
            assert int(re.search(r"node=(\d+)",
                guest.command("control stat /data/work/note.txt"))[1]) == original_node
            contains(guest.command("cat /data/work/note.txt"), source.read_text().strip())
            assert ".minik-trash" not in guest.command("ls /data")
            assert free_pages(guest.command("mem")) == baseline
            send(guest, command + " files")
            guest.until("(ESC exits)", timeout=120)
            key(qmp, "slash")
            text(qmp, "/data/work")
            key(qmp, "ret")
            guest.until("minikwm: repaint complete", timeout=120)
            show_desktop()
            move(qmp, (406 - 640) * args.scale, (708 - 400) * args.scale)
            files_dock()
            key(qmp, "t")
            guest.until("Move selected item to Trash?", timeout=120)
            confirmation = screenshot(qmp, root / "hidden-keys-visible-confirmation.ppm")
            assert sample(confirmation, 1000, 120) == header
            key(qmp, "ret")
            guest.until("Moved to Trash and flushed.", timeout=120)
            key(qmp, "g")
            guest.until("Trash: U restores", timeout=120)
            guest.until("minikwm: repaint complete", timeout=120)
            trash_image = screenshot(qmp, root / "hidden-keys-visible-trash.ppm")
            assert sample(trash_image, 1000, 120) == header
            assert sample(trash_image, 1000, 230) == selected
            key(qmp, "u")
            guest.until("Restored and flushed without overwriting", timeout=120)
            key(qmp, "f10")
            guest.until("minik> ", timeout=120)
            assert int(re.search(r"node=(\d+)",
                guest.command("control stat /data/work/note.txt"))[1]) == original_node
            contains(guest.command("cat /data/work/note.txt"), source.read_text().strip())
            assert not re.search(r"\bt[0-9a-f]{24}\b",
                                 guest.command("ls /data/.minik-trash/info"))
            assert free_pages(guest.command("mem")) == baseline
            guest.halt()
            result.update(cpus=args.cpus, hidden_keys="T+Enter preserves inode/bytes and creates no Trash namespace",
                          reopening="real Files Dock reopens; visible confirmation/T/G/U restores inode/bytes",
                          cleanup="exact native resource reclamation")
            (root / "results.json").write_text(json.dumps(result, indent=2))
            print(json.dumps({"evidence": str(root), **result}, indent=2))
            return
        key(qmp, "slash")
        text(qmp, "/data/work")
        key(qmp, "ret")
        time.sleep(1)
        key(qmp, "ret")
        time.sleep(1)
        screenshot(qmp, root / "02-preview.ppm")
        key(qmp, "c")
        key(qmp, "v")
        text(qmp, "/data/work/copied.txt")
        key(qmp, "ret")
        guest.until("Operation saved.", timeout=60)
        key(qmp, "down")
        key(qmp, "x")
        key(qmp, "v")
        text(qmp, "/data/work/moved.txt")
        key(qmp, "ret")
        guest.until("Operation saved.", timeout=60)
        # Selection is clamped after refresh: moved.txt remains the selected second entry.
        key(qmp, "delete")
        guest.until("Enter confirms; Esc cancels", timeout=60)
        key(qmp, "esc")
        key(qmp, "delete")
        key(qmp, "ret")
        guest.until("Deleted and flushed", timeout=60)
        screenshot(qmp, root / "03-files-operations.ppm")
        key(qmp, "f10")
        guest.until("minik> ", timeout=60)
        contains(guest.command("cat /data/work/note.txt"), source.read_text().strip())
        contains(guest.command("ls /data/work"), "note.txt")
        assert "copied.txt" not in guest.command("ls /data/work")
        assert "moved.txt" not in guest.command("ls /data/work")
        assert free_pages(guest.command("mem")) == baseline
        result["native_file_operations"] = "preview/copy/move/delete-cancel/delete-confirm; source retained"
        if args.trash:
            def start_files(location="/data/work"):
                send(guest, command + " files")
                guest.until("(ESC exits)", timeout=120)
                key(qmp, "slash")
                text(qmp, location)
                key(qmp, "ret")
                time.sleep(1)

            def stop_files():
                key(qmp, "f10")
                guest.until("minik> ", timeout=120)
                assert free_pages(guest.command("mem")) == baseline

            def move_trash(index=1):
                for _ in range(index):
                    key(qmp, "down")
                key(qmp, "t")
                guest.until("Move selected item to Trash?", timeout=120)
                key(qmp, "ret")
                output = guest.until("Moved to Trash and flushed.", timeout=120)
                match = re.search(r"trash: moved (t[0-9a-f]{24})", output)
                assert match, output
                return match[1]

            def open_trash(sidebar=False):
                if sidebar:
                    move(qmp, (600 - 640) * args.scale, (316 - 400) * args.scale)
                    mouse(qmp, button=True)
                    mouse(qmp, button=False)
                    guest.until("minikwm: repaint complete", timeout=120)
                    screenshot(qmp, root / "trash-real-sidebar.ppm")
                    return
                else:
                    key(qmp, "g")
                guest.until("Trash: U restores", timeout=120)

            def node(path):
                return int(re.search(r"node=(\d+)", guest.command("control stat " + path))[1])

            payload = "native-trash-payload"
            guest.command("write /data/work/trash.txt " + payload)
            source_node = node("/data/work/trash.txt")
            start_files()
            key(qmp, "down")
            key(qmp, "t")
            guest.until("Move selected item to Trash?", timeout=120)
            key(qmp, "esc")
            time.sleep(0.5)
            key(qmp, "t")
            guest.until("Move selected item to Trash?", timeout=120)
            key(qmp, "ret")
            moved = guest.until("Moved to Trash and flushed.", timeout=120)
            tx = re.search(r"trash: moved (t[0-9a-f]{24})", moved)[1]
            open_trash(sidebar=True)
            key(qmp, "u")
            guest.until("Restored and flushed without overwriting", timeout=120)
            stop_files()
            assert node("/data/work/trash.txt") == source_node
            contains(guest.command("cat /data/work/trash.txt"), payload)
            start_files()
            tx = move_trash()
            open_trash()
            key(qmp, "e")
            guest.until("Empty ALL Trash permanently?", timeout=120)
            key(qmp, "esc")
            screenshot(qmp, root / "trash-empty-cancelled.ppm")
            stop_files()
            stored = "/data/.minik-trash/files/" + tx
            info = "/data/.minik-trash/info/" + tx
            assert node(stored) == source_node
            contains(guest.command("cat " + stored), payload)
            # A real cold boot must preserve both journal and moved inode.
            guest.halt()
            qmp.socket.close()
            qmp = None
            (root / "trash-before-reboot.log").write_bytes(guest.transcript)
            guest.close()
            guest = Minik(iso=args.iso, disk=disk, network=False, cpus=args.cpus, qmp=root / "trash-reboot.sock")
            guest.until("minik> ")
            baseline = free_pages(guest.command("mem"))
            qmp = Monitor(root / "trash-reboot.sock")
            assert node(stored) == source_node
            guest.command("write /data/work/trash.txt replacement")
            replacement_node = node("/data/work/trash.txt")
            assert replacement_node != source_node
            start_files()
            open_trash()
            key(qmp, "u")
            guest.until("already exists", timeout=120)
            screenshot(qmp, root / "trash-restore-collision.ppm")
            stop_files()
            assert node(stored) == source_node
            assert node("/data/work/trash.txt") == replacement_node
            contains(guest.command("cat " + stored), payload)
            contains(guest.command("cat /data/work/trash.txt"), "replacement")
            start_files()
            key(qmp, "down")
            key(qmp, "delete")
            guest.until("Enter confirms; Esc cancels", timeout=120)
            key(qmp, "ret")
            guest.until("Deleted and flushed", timeout=120)
            open_trash()
            key(qmp, "u")
            guest.until("Restored and flushed without overwriting", timeout=120)
            stop_files()
            assert node("/data/work/trash.txt") == source_node
            # Simulate interrupted journal stages with actual native writes/stat IDs.
            record = f"MTR1 {source_node} /data/work/trash.txt"
            guest.command(f"write {info} {record}")
            start_files()
            key(qmp, "h")
            guest.until("Safe pending metadata repaired", timeout=120)
            stop_files()
            assert tx not in guest.command("ls /data/.minik-trash/info")
            contains(guest.command("cat /data/work/trash.txt"), payload)
            guest.command(f"write {info} MTR1 {source_node} /data/work/trazh.txt")
            start_files()
            key(qmp, "h")
            guest.until("not found", timeout=120)
            stop_files()
            contains(guest.command("cat " + info), "/data/work/trazh.txt")
            guest.command(f"write {info} {record}")
            start_files()
            key(qmp, "h")
            guest.until("Safe pending metadata repaired", timeout=120)
            stop_files()
            start_files()
            tx = move_trash()
            stop_files()
            stored = "/data/.minik-trash/files/" + tx
            orphan = "t" + "f" * 24
            orphan_path = "/data/.minik-trash/files/" + orphan
            guest.command("write " + orphan_path + " orphan-payload")
            orphan_node = node(orphan_path)
            start_files()
            key(qmp, "g")
            guest.until("not found", timeout=120)
            key(qmp, "e")
            guest.until("Empty ALL Trash permanently?", timeout=120)
            key(qmp, "ret")
            guest.until("not found", timeout=120)
            stop_files()
            contains(guest.command("cat " + stored), payload)
            contains(guest.command("cat " + orphan_path), "orphan-payload")
            # Explicit manual metadata repair for this generated orphan, never invented by the UI.
            guest.command(f"write /data/.minik-trash/info/{orphan} MTR1 {orphan_node} /data/work/orphan.txt")
            start_files()
            open_trash()
            key(qmp, "e")
            guest.until("Empty ALL Trash permanently?", timeout=120)
            key(qmp, "ret")
            guest.until("Trash emptied and flushed.", timeout=120)
            screenshot(qmp, root / "trash-confirmed-empty.ppm")
            stop_files()
            assert tx not in guest.command("ls /data/.minik-trash/files")
            assert orphan not in guest.command("ls /data/.minik-trash/info")
            guest.command("mkdir /data/work/tree")
            guest.command("write /data/work/tree/leaf.txt nested-payload")
            start_files()
            tx = move_trash()
            open_trash()
            key(qmp, "e")
            guest.until("Empty ALL Trash permanently?", timeout=120)
            key(qmp, "ret")
            guest.until("Trash emptied and flushed.", timeout=120)
            stop_files()
            assert "tree" not in guest.command("ls /data/work")
            if args.scale == 1:
                # Leave the legacy32-node disk's optional font slots for this deep tree.
                deep = "/data/work/deep"
                assert guest.command("mkdir " + deep) == "minik> "
                for _ in range(16):
                    deep += "/d"
                    assert guest.command("mkdir " + deep) == "minik> "
                assert guest.command("write " + deep + "/leaf.txt depth-bound-payload") == "minik> "
                start_files()
                tx = move_trash()
                open_trash()
                key(qmp, "e")
                guest.until("Empty ALL Trash permanently?", timeout=120)
                key(qmp, "ret")
                guest.until("too large", timeout=120)
                stop_files()
                stored_leaf = "/data/.minik-trash/files/" + tx + "/d" * 16 + "/leaf.txt"
                contains(guest.command("cat " + stored_leaf), "depth-bound-payload")
                start_files()
                open_trash()
                key(qmp, "u")
                guest.until("Restored and flushed without overwriting", timeout=120)
                stop_files()
                contains(guest.command("cat " + deep + "/leaf.txt"), "depth-bound-payload")
            contains(guest.command("cat /data/work/note.txt"), source.read_text().strip())
            result["trash"] = "native cancel/sidebar/move/restore/coldboot/inode+data collision/pending-journal repair/ambiguous-orphan preservation/confirmed recursive empty; protected source unchanged"
            if args.scale == 1:
                result["trash_depth"] = "depth17 preflight preserves payload and allows restore"
        send(guest, command + " settings")
        ready = guest.until("(ESC exits)", timeout=120)
        dimensions = re.search(r"pointer=(\d+),(\d+)", ready)
        x, y = map(int, dimensions.groups())
        scale = args.scale
        move(qmp, (70 - x) * scale, (238 - y) * scale)
        mouse(qmp, button=True)
        mouse(qmp, button=False)
        move(qmp, 300 * scale, 70 * scale)
        mouse(qmp, button=True)
        mouse(qmp, button=False)
        guest.until("Preferences saved and flushed", timeout=60)
        guest.until("minikwm: repaint complete", timeout=90)
        changed = screenshot(qmp, root / "04-settings-light.ppm")
        assert pixel(changed, 740 * scale, 400 * scale) == (0xf3, 0xf5, 0xf9)
        key(qmp, "f10")
        guest.until("minik> ", timeout=60)
        contains(guest.command("cat /data/desktop.prefs"), "MDP1")
        assert free_pages(guest.command("mem")) == baseline
        # A reboot also verifies storage durability, independent of PS/2 rearm timing.
        guest.halt()
        qmp.socket.close()
        qmp = None
        (root / "operations.log").write_bytes(guest.transcript)
        guest.close()
        guest = Minik(iso=args.iso,disk=disk,network=False,cpus=args.cpus,qmp=root / "reboot.sock")
        guest.until("minik> ")
        baseline=free_pages(guest.command("mem"))
        qmp=Monitor(root / "reboot.sock")
        send(guest, command + " settings")
        ready = guest.until("(ESC exits)", timeout=120)
        restored = screenshot(qmp, root / "05-settings-restored.ppm")
        assert pixel(restored, 740 * scale, 400 * scale) == (0xf3, 0xf5, 0xf9)
        if scale == 2:
            atlas=(ROOT / "apps/assets/inter-gray-32.bin").read_bytes()
            advance=(ROOT / "apps/assets/inter-gray.bin").read_bytes()[ord("S")-32]*2
            samples=0
            for yy in range(40):
                for xx in range(advance):
                    at=(ord("S")-32)*1600+yy*40+xx
                    alpha=((atlas[at//2]>>4) if at%2==0 else (atlas[at//2]&15))*17
                    if not alpha:
                        continue
                    background=(0x36,0x37,0x40)
                    expected=tuple((c*(255-alpha)+f*alpha+127)//255 for c,f in zip(background,(0xf1,0xf1,0xf5)))
                    assert pixel(restored,252+xx,146+yy)==expected, (xx,yy,alpha)
                    samples+=1
            assert samples>100
            result["physical_font_pixels"]=f"{samples} real32px Inter glyph samples match native scanout exactly"
        key(qmp, "f10")
        guest.until("minik> ", timeout=60)
        assert free_pages(guest.command("mem")) == baseline
        result["settings"] = "native preferences saved/flushed/reloaded; actual light surface pixels"
        send(guest,command+" mail")
        ready=guest.until("(ESC exits)",timeout=120)
        contains(ready,"mail: ready; no account connected")
        contains(ready,"focus=2")
        screenshot(qmp,root/"06-mail-unconfigured.ppm")
        move(qmp,(140-640)*scale,(160-400)*scale)
        mouse(qmp,button=True)
        mouse(qmp,button=False)
        guest.until("MissingConfiguration",timeout=90)
        guest.until("minikwm: repaint complete",timeout=90)
        key(qmp,"c")
        text(qmp,"reader")
        key(qmp,"tab")
        text(qmp,"subject")
        key(qmp,"tab")
        text(qmp,"plain body")
        key(qmp,"ret")
        guest.until("Enter confirms",timeout=90)
        key(qmp,"esc")
        screenshot(qmp,root/"07-mail-compose-cancelled.ppm")
        key(qmp,"f10")
        stopped=guest.until("minik> ",timeout=90)
        assert "Provider accepted" not in stopped
        assert free_pages(guest.command("mem"))==baseline
        result["mail_frontend"]="honest unconfigured account, native MissingConfiguration, composition/cancel, no fake send"
        result["cleanup"] = "all launch/close cycles returned physical free-page baseline"
        result["cpus"] = args.cpus
        (root / "results.json").write_text(json.dumps(result, indent=2))
        guest.halt()
        print(json.dumps({"evidence": str(root), **result}, indent=2))
    finally:
        if qmp:
            qmp.socket.close()
        (root / "guest.log").write_bytes(guest.transcript)
        guest.close()


if __name__ == "__main__":
    main()
