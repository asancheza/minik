#!/usr/bin/env python3
"""Private native Music window/input/PCM/lifecycle proof, never a user's VM."""
import argparse
import array
import hashlib
import json
from pathlib import Path
import re
import runpy
import subprocess
import tempfile
import time
import wave

from smoke import Minik, ROOT, contains, free_pages
from minikwm import Monitor, move, mouse, screenshot, send, provision, upgrade

keys = runpy.run_path(str(ROOT / "tools/graphical-terminal.py"))["keys"]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", type=Path, required=True)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--evidence", type=Path, required=True)
    parser.add_argument("--cpus", type=int, choices=(2, 4), default=2)
    parser.add_argument("--scale", type=int, choices=(1, 2), default=1)
    parser.add_argument("--error", choices=("missing", "audio", "profile"))
    parser.add_argument("--arcade-dock", action="store_true",
                        help="Use the eleven-item Music/Arcade Dock")
    parser.add_argument("--expanded-dock", action="store_true",
                        help="Use the production twelve-item Dock including Trash")
    args = parser.parse_args()
    args.evidence.mkdir(parents=True, exist_ok=True)
    root = Path(tempfile.mkdtemp(prefix="music-", dir=args.evidence)).resolve()
    blank, disk, binary = root / "blank.img", root / "desktop.img", root / "minikwm"
    subprocess.run(["x86_64-linux-gnu-objcopy", "--strip-all", args.binary, binary], check=True)
    assert binary.stat().st_size <= 2 * 1024 * 1024, "preserve MinikFS file capacity"
    qemu_args = ["-vga", "std", "-global", "VGA.vgamem_mb=32",
                 "-global", "VGA.xres=2560", "-global", "VGA.yres=1600"] if args.scale == 2 else []
    provision(blank)
    guest = Minik(iso=args.iso, disk=blank, network=False, cpus=args.cpus, qemu_args=qemu_args)
    try:
        guest.until("minik> ", timeout=90)
        guest.halt()
    finally:
        guest.close()
    additions = [f"/data/minikwm={binary}",
                 f"/data/mono-large.bin={ROOT/'apps/assets/mono-large.bin'}",
                 f"/data/inter-gray-32.bin={ROOT/'apps/assets/inter-gray-32.bin'}",
                 f"/data/music-CREDITS={ROOT/'apps/music/NOTICE'}",
                 f"/data/PL-MPEG-NOTICE={ROOT/'apps/media/NOTICE'}"]
    if args.error != "missing":
        additions += [f"/data/music/{name}={ROOT/'apps/music'/name}" for name in
                      ("final-bell.mp2", "night.mp2", "inspiration.mp2", "catalog.json")]
    upgrade(blank, disk, version=4, additions=additions)
    capture = root / "music.wav"
    if args.error != "audio":
        qemu_args += ["-audiodev", f"wav,id=music,path={capture},out.frequency=48000,out.channels=2,out.format=s16",
                      "-device", "AC97,audiodev=music"]
    guest = Minik(iso=args.iso, disk=disk, network=False, cpus=args.cpus, qmp=root / "qmp.sock",
                  qemu_args=qemu_args)
    qmp = None
    position = [640, 400]
    snapshots = []
    launch = "/data/minikwm --loop apps --trace"
    dock_music_x = 900 if args.expanded_dock else 938 if args.arcade_dock else 976
    if args.error != "profile":
        launch += " --desktop-profile"
    if args.scale == 2:
        launch += " --scale 2"

    def point(x, y):
        move(qmp, (x - position[0]) * args.scale, (y - position[1]) * args.scale)
        position[:] = [x, y]

    def click(x, y):
        point(x, y)
        mouse(qmp, button=True)
        mouse(qmp, button=False)

    def expect(index, state, **fields):
        for _ in range(32):
            text = guest.until(f"music-ui: index={index} state={state}", timeout=30)
            text += guest.until("\n", timeout=30)
            line = text[text.rfind("music-ui: index="):].strip()
            values = dict(re.findall(r"(\w+)=(None|Some\(\w+\)|\w+)", line))
            if all(values.get(k) == str(v).lower() for k, v in fields.items()):
                snapshots.append(values)
                return values
        raise AssertionError(f"Music did not reach requested state: {fields}")

    def image(name):
        shot = screenshot(qmp, root / f"{name}.ppm")
        assert shot[:2] == (1280 * args.scale, 800 * args.scale)
        return shot

    try:
        guest.until("minik> ", timeout=90)
        baseline = free_pages(guest.command("mem"))
        qmp = Monitor(root / "qmp.sock")
        send(guest, launch)
        guest.until("(ESC exits)", timeout=120)
        image("application-grid-nine-real-apps")
        keys(qmp, "home")
        for index in range(1, 9):
            keys(qmp, "right")
            guest.until(f"applications: menu=true selected={index}", timeout=120)
            guest.until("minikwm: repaint complete", timeout=120)
        image("music-selected-grid")
        keys(qmp, "ret")
        guest.until("applications: opened Music existing=false", timeout=120)
        expect(0, "None", loaded=False)
        guest.until("minikwm: repaint complete", timeout=120)
        image("music-library-ready")
        click(467, 521)
        if args.error:
            guest.until("Music: ", timeout=30)
            expect(0, "None", loaded=False)
            guest.until("minikwm: repaint complete", timeout=120)
            image(f"music-real-{args.error}-error")
        else:
            expect(0, "Some(Playing)", duration=54168, loaded=True)
            guest.until("minikwm: repaint complete", timeout=120)
            image("music-final-bell-playing")
            point(650, 110)
            mouse(qmp, button=True)
            move(qmp, 50 * args.scale, 30 * args.scale)
            position[:] = [700, 140]
            mouse(qmp, button=False)
            guest.until("minikwm: focus=2 window=150,126", timeout=120)
            guest.until("minikwm: repaint complete", timeout=120)
            image("music-real-drag-playing")
            mouse(qmp, button=True)
            move(qmp, -50 * args.scale, -30 * args.scale)
            position[:] = [650, 110]
            mouse(qmp, button=False)
            guest.until("minikwm: focus=2 window=100,96", timeout=120)
            guest.until("minikwm: repaint complete", timeout=120)
            time.sleep(1.2)
            keys(qmp, "spc")
            paused = expect(0, "Some(Paused)")
            guest.until("minikwm: repaint complete", timeout=120)
            image("music-real-pause")
            time.sleep(0.35)
            keys(qmp, "m")
            muted = expect(0, "Some(Paused)", muted=True)
            assert muted["position"] == paused["position"], "pause must stop real PCM clock"
            keys(qmp, "m")
            expect(0, "Some(Paused)", muted=False)
            click(476, 561)
            expect(0, "Some(Paused)", volume=500)
            click(611, 475)
            expect(0, "Some(Paused)", position=27084)
            guest.until("minikwm: repaint complete", timeout=120)
            image("music-actual-seek-volume")
            click(150, 288)
            expect(1, "Some(Paused)", duration=43512)
            keys(qmp, "spc")
            expect(1, "Some(Playing)")
            click(855, 475)
            expect(1, "Some(Playing)", position=43423)
            expect(2, "Some(Playing)", duration=128136)
            guest.until("minikwm: repaint complete", timeout=120)
            image("music-native-drain-next")
            click(677, 521)
            expect(2, "Some(Playing)", repeat=True)
            click(855, 475)
            expect(2, "Some(Playing)", position=127874)
            repeated = expect(2, "Some(Playing)", repeat=True)
            for _ in range(8):
                if int(repeated["position"]) < 2000:
                    break
                repeated = expect(2, "Some(Playing)", repeat=True)
            assert int(repeated["position"]) < 2000, "actual drain must repeat, not fake timer"
            keys(qmp, "s")
            expect(2, "Some(Paused)", position=0, stopped=True)
            guest.until("minikwm: repaint complete", timeout=120)
            image("music-real-stop-zero")
            keys(qmp, "b")
            expect(1, "Some(Paused)", duration=43512)
            keys(qmp, "spc")
            expect(1, "Some(Playing)")
            click(137, 111)
            guest.until("minikwm: repaint complete", timeout=120)
            keys(qmp, "s")
            time.sleep(1.1)
            click(dock_music_x, 708)
            guest.until("applications: opened Music existing=true", timeout=120)
            resumed = expect(1, "Some(Playing)")
            assert int(resumed["position"]) >= 1000, "minimize must retain real playing owner; hidden S cannot stop it"
            guest.until("minikwm: repaint complete", timeout=120)
            image("music-background-retained")
        click(116, 111)
        guest.until("music-ui: closed; decoder/audio released", timeout=120)
        guest.until("minikwm: repaint complete", timeout=120)
        click(dock_music_x, 708)
        guest.until("applications: opened Music existing=false", timeout=120)
        expect(0, "None", loaded=False)
        guest.until("minikwm: repaint complete", timeout=120)
        image("music-reopened-clean")
        keys(qmp, "f10")
        contains(guest.until("minik> ", timeout=120), "display: released")
        final = free_pages(guest.command("mem"))
        assert final == baseline, (baseline, final)
        transcript = guest.transcript.decode(errors="replace")
        if not args.error:
            underruns = [int(value) for value in re.findall(r"underruns: (\d+)", transcript)]
            assert underruns and max(underruns) == 0, underruns
        guest.halt()
    finally:
        (root / "serial.log").write_bytes(guest.transcript)
        if qmp:
            qmp.close()
        guest.close()
    pcm = None
    if not args.error:
        with wave.open(str(capture), "rb") as stream:
            assert stream.getframerate() == 48000 and stream.getnchannels() == 2 and stream.getsampwidth() == 2
            samples = array.array("h", stream.readframes(stream.getnframes()))
            assert samples and max(map(abs, samples)) > 100, "actual CC0 PCM, not silent fake controls"
            pcm = {"rate": 48000, "channels": 2, "frames": len(samples) // 2, "peak": max(map(abs, samples))}
    result = {"cpus": args.cpus, "physical": [1280 * args.scale, 800 * args.scale],
              "host_sha256": hashlib.sha256(binary.read_bytes()).hexdigest(),
              "iso_sha256": hashlib.sha256(args.iso.read_bytes()).hexdigest(),
              "snapshots": snapshots, "pcm": pcm, "error": args.error,
              "baseline_free": baseline, "final_free": final, "binary_bytes": binary.stat().st_size,
              "launch": launch, "hardware_utm_audio": "not verified"}
    (root / "proof.json").write_text(json.dumps(result, indent=2) + "\n")
    print(f"PASS native Music desktop: {root}\n{json.dumps(result)}")


if __name__ == "__main__":
    main()
