#!/usr/bin/env python3
"""Exercise production Applications entries on a new private composed disk."""
import argparse
import array
import hashlib
import json
from pathlib import Path
import re
import runpy
import shutil
import struct
import tempfile
import wave

from smoke import Minik, ROOT, free_pages
from minikwm import Monitor, key, mouse, move, provision, screenshot, send, upgrade

APPS = [
    "Files", "Settings", "Browser", "Video", "Minesweeper", "Tetris", "Mail",
    "Terminal", "Music", "Arcade", "Notes", "Calendar", "Activity Monitor",
    "Photos", "App Store", "Calculator", "Office", "Messages", "Text Editor",
    "Disk Utility", "App Monitor", "Preview",
]


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def payloads(dist, clip, dictionary, output, preview_pdf=None):
    files = [(f"/data/{name}", dist / name) for name in
             ("minikwm", "calculator", "office", "messages", "text-editor",
              "disk-utility", "app-monitor", "preview")]
    files += [(f"/data/{name}", ROOT / "apps/assets" / name) for name in
              ("mono-large.bin", "inter-gray-32.bin", "browser-sans.ttf",
               "browser-sans-bold.ttf", "browser-serif.ttf", "browser-serif-bold.ttf")]
    notices = output / "THIRD-PARTY-NOTICES"
    licenses = ("apps/assets/NOTICE.md", "apps/assets/INTER-LICENSE",
                "apps/assets/DEJAVU-LICENSE", "apps/music/NOTICE",
                "packages/preview/assets/NOTICE", "packages/preview/assets/DEJAVU-LICENSE",
                "packages/pdf-toolkit/NOTICE", "packages/pdf-toolkit/LICENSE",
                "packages/pdf-toolkit/licenses/PDFium-LICENSE", "apps/image/NOTICE",
                "apps/image/LICENSE")
    notices.write_bytes(b"".join(
        f"\n===== {name} (complete original) =====\n".encode() + (ROOT / name).read_bytes()
        for name in licenses))
    files += [("/data/THIRD-PARTY-NOTICES", notices),
              ("/data/PL-MPEG-NOTICE", ROOT / "apps/media/NOTICE"),
              ("/data/earth.mpg", clip),
              ("/data/brotli-dictionary.bin", dictionary)]
    catalog = json.loads((ROOT / "apps/music/catalog.json").read_text())
    files += [(f"/data/music/{name}", ROOT / "apps/music" / name) for name in
              [track["file"] for track in catalog] + ["catalog.json"]]
    if preview_pdf is not None:
        files.append(("/data/preview-proof.pdf", preview_pdf.resolve()))
    return files


def verify_payloads(disk, manifest):
    with disk.open("rb") as image:
        image.seek(8)
        version = int.from_bytes(image.read(4), "little")
        if version == 5:
            from minikfs5 import INODES, PAYLOAD, read_sector, validate

            nodes = validate(image)
            header = read_sector(image, 0)
            capacity = struct.unpack_from("<I", header, 20)[0]
            data = struct.unpack_from("<Q", header, 48)[0]
            paths = {}
            for index, node in nodes.items():
                if node[0] != 1 or node[7]:
                    continue
                parts = []
                current = index
                while current:
                    parts.append(nodes[current][2].decode())
                    current = nodes[current][1]
                paths["/data/" + "/".join(reversed(parts))] = index
            for item in manifest:
                index = paths[item["destination"]]
                length = nodes[index][3]
                assert length == item["bytes"], item
                inode = read_sector(image, INODES + index)
                block = struct.unpack_from("<I", inode, 16)[0]
                actual = hashlib.sha256()
                remaining = length
                for _ in range((length + PAYLOAD - 1) // PAYLOAD):
                    extent = read_sector(image, data + (block - 1) * 8)
                    size = min(PAYLOAD, remaining)
                    chunk = image.read(size)
                    if len(chunk) != size:
                        raise ValueError("truncated frozen payload")
                    actual.update(chunk)
                    remaining -= size
                    block = struct.unpack_from("<I", extent, 8)[0]
                assert actual.hexdigest() == item["sha256"], item
            available = capacity - len(nodes)
            autoboot = "/data/desktop-startup" in paths
        elif version == 4:
            image.seek(0)
            disk_bytes = image.read()
            storage = runpy.run_path(str(ROOT / "tools/upgrade-image.py"))
            nodes = storage["validate_image"](disk_bytes)
            paths = {node[3].decode(): index for index, node in enumerate(nodes)
                     if node and node[0] == 1}
            for item in manifest:
                index = paths[item["destination"]]
                record = 512 + index * 64
                length = int.from_bytes(disk_bytes[record + 4:record + 8], "little")
                offset = storage["METADATA"] + index * storage["LARGE_CAPACITY"]
                actual = disk_bytes[offset:offset + length]
                assert length == item["bytes"] and hashlib.sha256(actual).hexdigest() == item["sha256"], item
            available = sum(node is None for node in nodes)
            autoboot = "/data/desktop-startup" in paths
        else:
            raise ValueError("require a frozen MinikFS V4 or V5 disk")
    assert available >= (8 if autoboot else 9), f"insufficient persistent data nodes: {available}"
    return dict(disk_format=version, initial_free_nodes=available, persistent_autoboot=autoboot)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("iso", "dist", "clip", "dictionary", "evidence"):
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument("--disk", type=Path,
                        help="Copy an already frozen composed disk instead of preparing a new one")
    parser.add_argument("--preview-pdf", type=Path,
                        help="Optional real PDF; consumes a data node, never weakens free-node guard")
    parser.add_argument("--cpus", type=int, choices=(2, 4), required=True)
    parser.add_argument("--indices", type=int, nargs="+", default=list(range(len(APPS))))
    parser.add_argument("--gallery", action="store_true",
                        help="Show real Music playback and enter/save native Office Docs/Sheets examples")
    parser.add_argument("--browser-url",
                        help="Load an actual URL through the native address field and require HTTP 200")
    args = parser.parse_args()
    assert all(0 <= index < len(APPS) for index in args.indices)
    args.evidence.mkdir(parents=True, exist_ok=True)
    root = Path(tempfile.mkdtemp(prefix=f"finished-{args.cpus}-",
                                dir=args.evidence)).resolve()
    disk = root / "composed.img"
    pcm_path = root / "music.wav"
    audio = (f"wav,id=audio,path={pcm_path},out.frequency=48000,out.channels=2,out.format=s16"
             if args.gallery else "none,id=audio")
    qemu = ("-vga", "std", "-global", "VGA.vgamem_mb=32",
            "-audiodev", audio, "-device", "AC97,audiodev=audio")
    files = payloads(args.dist.resolve(), args.clip.resolve(), args.dictionary.resolve(), root,
                     args.preview_pdf)
    manifest = [dict(destination=name, source=str(path), bytes=path.stat().st_size,
                     sha256=digest(path)) for name, path in files]
    assert all(item["bytes"] <= 2 * 1024 * 1024 for item in manifest)
    if args.disk:
        shutil.copyfile(args.disk, disk)
    else:
        blank = root / "blank.img"
        provision(blank)
        formatter = Minik(iso=args.iso.resolve(), disk=blank, network=False,
                          cpus=args.cpus, qemu_args=qemu)
        try:
            formatter.until("minik> ", timeout=120)
            formatter.halt()
        finally:
            (root / "format.log").write_bytes(formatter.transcript)
            formatter.close()
        upgrade(blank, disk, version=4,
                additions=[f"{name}={path}" for name, path in files])
    storage_info = verify_payloads(disk, manifest)
    autoboot = storage_info["persistent_autoboot"]
    prepared = dict(iso_sha256=digest(args.iso), disk_sha256=digest(disk),
                    source_disk_sha256=digest(args.disk) if args.disk else None,
                    driver_sha256=digest(Path(__file__)),
                    payloads=manifest, verified_payloads_from_disk=True,
                    **storage_info,
                    cpus=args.cpus, ram_mib=128, private=True)
    (root / "prepared.json").write_text(json.dumps(prepared, indent=2) + "\n")
    guest = Minik(iso=args.iso.resolve(), disk=disk, network=True, cpus=args.cpus,
                  qmp=root / "qmp.sock", qemu_args=qemu, capture=str(root / "network.pcap"))
    monitor = None
    results = []
    try:
        monitor = Monitor(root / "qmp.sock")
        if autoboot:
            guest.until(f"applications: ready F1/menu; {len(APPS)} actual native frontends; state retained",
                        timeout=180)
            screenshot(monitor, root / "persistent-autoboot.ppm")
            key(monitor, "f10")
        guest.until("minik> ", timeout=120)
        baseline = free_pages(guest.command("mem"))
        send(guest, "/data/minikwm --desktop-profile apps --trace")
        guest.until(f"applications: ready F1/menu; {len(APPS)} actual native frontends; state retained",
                    timeout=180)
        position = [640, 400]

        def click(x, y):
            move(monitor, x - position[0], y - position[1])
            position[:] = [x, y]
            mouse(monitor, button=True)
            mouse(monitor, button=False)

        # Dismiss the initial grid, then open each entry using actual PS2 clicks.
        key(monitor, "esc")
        guest.until("minikwm: repaint complete", timeout=180)
        for index in args.indices:
            key(monitor, "f1")
            guest.until("applications: menu=true", timeout=180)
            guest.until("minikwm: repaint complete", timeout=180)
            click(334 + index % 5 * 122 + 48, 105 + index // 5 * 118 + 40)
            opened = guest.until(f"applications: opened {APPS[index]}", timeout=180)
            painted = guest.until("minikwm: repaint complete", timeout=180)
            if index == 3:
                assert re.search(r"video: loaded [1-9]\d*x[1-9]\d* RGB24; native window;", opened), \
                    "Video capture requires a decoded native frame, not an error/loading window"
            # The real frame must contain content, not only a launch log.
            if index >= 15:
                if "gui: frame pid=" not in opened + painted:
                    guest.until("gui: frame pid=", timeout=180)
                    guest.until("minikwm: repaint complete", timeout=180)
            if args.browser_url and index == 2:
                terminal = runpy.run_path(str(ROOT / "tools/graphical-terminal.py"))
                terminal["keys"](monitor, "ctrl", "l")
                terminal["text"](monitor, args.browser_url)
                key(monitor, "ret")
                guest.until("browser: state HTTP=200 ", timeout=180)
                guest.until("minikwm: repaint complete", timeout=180)
            if args.gallery and index == 8:
                click(467, 521)
                guest.until("music-ui: index=0 state=Some(Playing)", timeout=120)
                guest.until("minikwm: repaint complete", timeout=120)
            if args.gallery and index == 9:
                screenshot(monitor, root / "09-Arcade-Menu.ppm")
                for code in ("right", "right", "right", "ret"):
                    key(monitor, code)
                guest.until("arcade: selected kind=2048", timeout=120)
                guest.until("minikwm: repaint complete", timeout=120)
                key(monitor, "left")
                key(monitor, "up")
                guest.until("minikwm: repaint complete", timeout=120)
            if args.gallery and index == 15:
                for code in ("1", "2", "slash", "3", "equal"):
                    key(monitor, code)
                guest.until("calculator-client: display=4 error=None", timeout=120)
                guest.until("minikwm: repaint complete", timeout=120)
            if args.gallery and index == 16:
                terminal = runpy.run_path(str(ROOT / "tools/graphical-terminal.py"))
                terminal["text"](monitor, "Minik Office")
                guest.until("doc_bytes=12", timeout=120)
                guest.until("minikwm: repaint complete", timeout=120)
                click(306, 140)
                guest.until("status=Saved native file", timeout=120)
                guest.until("minikwm: repaint complete", timeout=120)
            if args.gallery and index == 18:
                terminal = runpy.run_path(str(ROOT / "tools/graphical-terminal.py"))
                text = "Minik Text Editor\n\nTyped and saved inside Minik.\nLocal files and native editing.\n"
                terminal["text"](monitor, text)
                terminal["keys"](monitor, "ctrl", "s")
                guest.until(f"text-editor: saved /data/document.txt bytes={len(text)} ", timeout=120)
                guest.until("minikwm: repaint complete", timeout=120)
            image = screenshot(monitor, root / f"{index:02d}-{APPS[index].replace(' ', '-')}.ppm")
            assert image[:2] == (1280, 800)
            assert len(set(image[2][::97])) > 8, "empty or unpainted framebuffer"
            if args.gallery and index == 16:
                click(181, 112)
                guest.until("module=Sheets", timeout=120)
                guest.until("minikwm: repaint complete", timeout=120)
                for code in ("1", "0", "ret", "right", "equal"):
                    key(monitor, code)
                terminal["keys"](monitor, "shift", "a")
                key(monitor, "1")
                terminal["keys"](monitor, "shift", "equal")
                key(monitor, "2")
                key(monitor, "ret")
                guest.until("value=12", timeout=120)
                click(306, 140)
                guest.until("status=Saved native file", timeout=120)
                guest.until("minikwm: repaint complete", timeout=120)
                screenshot(monitor, root / "16-Office-Sheets.ppm")
            if index == 0:
                close = (590, 128)
            elif index == 1:
                close = (40, 82)
            elif index == 7:
                close = (154, 142)
            elif index == 10:
                close = (110, 82)
            elif index == 15:
                close = (450, 114)
            elif index >= 16:
                close = (170, 78)
            else:
                close = (110, 114)
            click(*close)
            if index >= 15:
                guest.until("gui: reclaim baseline-free=", timeout=180)
            else:
                marker = {
                    2: "browser-ui: closed; resources retire with last owner",
                    3: "video-ui: closed; decoder resources released",
                    8: "music-ui: closed; decoder/audio released",
                    10: "notes-ui: closed; saved",
                    11: "calendar-ui: closed; saved events reload on reopen",
                    12: "activity-ui: closed; sampling released",
                    13: "photos-ui: closed; images/cache released",
                    14: "store-ui: closed; backend descriptors released; bounded state retained",
                }.get(index, f"applications: closed {APPS[index]} (state retained)")
                guest.until(marker, timeout=180)
            guest.until("minikwm: repaint complete", timeout=180)
            if index == 2:
                key(monitor, "q")
            results.append(dict(index=index, app=APPS[index], launched_by="PS2 Applications click",
                                closed_by="PS2 red window control", launch_output=opened))
        key(monitor, "f10")
        guest.until("minik> ", timeout=180)
        assert free_pages(guest.command("mem", timeout=120)) == baseline
        guest.halt()
        guards = [[int(v) for v in row] for row in re.findall(
            rb"smp: CPU (\d+) dispatch stack used=(\d+) budget=(\d+) margin=(\d+)",
            guest.transcript)]
        assert sorted(row[0] for row in guards) == list(range(args.cpus))
        assert all(budget == 65536 and used + margin == budget and margin >= 8192
                   for _, used, budget, margin in guards)
        report = dict(**prepared, apps=results, baseline_and_final_free_pages=baseline,
                      gallery_native_examples=args.gallery,
                      native_browser_url=args.browser_url,
                      guards=guards, halted=True, final_disk_sha256=digest(disk))
        if args.gallery and 8 in args.indices:
            with wave.open(str(pcm_path), "rb") as pcm:
                assert (pcm.getframerate(), pcm.getnchannels(), pcm.getsampwidth()) == (48000, 2, 2)
                samples = array.array("h", pcm.readframes(pcm.getnframes()))
            peak = max(map(abs, samples), default=0)
            assert peak > 100, "mixed-app playback must produce nonzero real PCM"
            report["music_pcm"] = dict(rate=48000, channels=2, frames=len(samples) // 2, peak=peak)
        if args.disk:
            assert digest(args.disk) == prepared["source_disk_sha256"], "release source disk changed"
        (root / "results.json").write_text(json.dumps(report, indent=2) + "\n")
        print(root)
    finally:
        (root / "serial.log").write_bytes(guest.transcript)
        if monitor:
            monitor.close()
        guest.close()


if __name__ == "__main__":
    main()
