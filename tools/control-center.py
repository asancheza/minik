#!/usr/bin/env python3
"""Native Control Center, Terminal BEL and private AC97 WAV proof; one guest at a time."""
import argparse
import array
import hashlib
import json
from pathlib import Path
import re
import runpy
import wave

from minikwm import Monitor, mouse, move, pixel, provision, screenshot, send, upgrade
from smoke import Minik, ROOT, free_pages

gui = runpy.run_path(str(ROOT / "tools/desktop-tmux.py"))
keys, read_for, text = gui["keys"], gui["read_for"], gui["text"]


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def pcm_segment(samples, bounds):
    begin, end = bounds
    # Ignore buffered transition edges; inspect the original middle PCM only.
    padding = max(8192, (end - begin) // 4)
    values = samples[max(0, (begin + padding - 44) // 2):(end - padding - 44) // 2]
    assert len(values) > 4000, (bounds, len(values))
    return values


def master_peaks(samples, ranges):
    peaks = [max(map(abs, pcm_segment(samples, bounds))) for bounds in ranges]
    assert peaks[0] > peaks[1] > peaks[4] > 0, peaks
    assert peaks[2] == peaks[3] == 0, peaks
    assert peaks[5] == peaks[0], peaks
    return peaks


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--evidence", type=Path, required=True)
    parser.add_argument("--scale", type=int, choices=(1, 2), required=True)
    parser.add_argument("--cpus", type=int, choices=(2, 4), required=True)
    parser.add_argument("--absent", action="store_true")
    args = parser.parse_args()
    root = args.evidence.resolve()
    root.mkdir(parents=True, exist_ok=False)
    scale = args.scale
    blank, disk = root / "blank.img", root / "private.img"
    video = ("-vga", "none", "-device", "VGA,vgamem_mb=32")
    provision(blank)
    guest = Minik(iso=args.iso.resolve(), disk=blank, cpus=args.cpus,
                  network=False, qemu_args=video)
    try:
        boot = guest.until("minik> ", timeout=120)
        assert f"display: Limine {1280 * scale}x{800 * scale} " in boot, boot
        guest.halt()
    finally:
        (root / "format.log").write_bytes(guest.transcript)
        guest.close()
    upgrade(blank, disk, version=5, additions=[
        *[f"/data/{name}={args.out.resolve() / name}" for name in ("minikwm", "audioprobe")],
        *[f"/data/{name}={ROOT / 'apps/assets' / name}" for name in
          ("mono-large.bin", "inter-gray-32.bin", "earthrise.mwp")],
        f"/data/music/final-bell.mp2={ROOT / 'apps/music/final-bell.mp2'}",
        f"/data/music/NOTICE={ROOT / 'apps/music/NOTICE'}",
    ])
    wav = root / "capture.wav"
    guest = Minik(iso=args.iso.resolve(), disk=disk, cpus=args.cpus,
                  network=not args.absent, capture=str(root / "network.pcap"),
                  qmp=root / "qmp.sock", qemu_args=video,
                  audio=None if args.absent else wav)
    monitor = None
    result = {"cpus": args.cpus, "scale": scale, "absent": args.absent,
              "iso_sha256": digest(args.iso),
              "binaries": {name: digest(args.out / name) for name in ("minikwm", "audioprobe")},
              "music_sha256": digest(ROOT / "apps/music/final-bell.mp2")}
    atlas = (ROOT / "apps/assets/inter-gray.bin").read_bytes()
    glyphs = ((ROOT / "apps/assets/inter-gray-32.bin").read_bytes()
              if scale == 2 else atlas[95:])
    cell = 20 * scale

    def label(image, value, x, y, color=(240, 244, 252)):
        checked = 0
        for character in value:
            for gy in range(cell):
                for gx in range(cell):
                    offset = (ord(character) - 32) * cell * cell + gy * cell + gx
                    alpha = (glyphs[offset // 2] >> (4 if offset % 2 == 0 else 0)) & 15
                    if alpha == 15:
                        checked += 1
                        if pixel(image, x * scale + gx, y * scale + gy) != color:
                            return False
            x += atlas[ord(character) - 32]
        assert checked > 20, value
        return True

    def shot(name, predicate):
        for _ in range(20):
            read_for(guest, .15)
            image = screenshot(monitor, root / f"{name}.ppm")
            if predicate(image):
                return image
        raise AssertionError(f"real framebuffer did not settle: {name}")

    def panel():
        guest.pending.clear()
        keys(monitor, "meta_l", "f3")
        guest.until("shortcut: code=61", timeout=120)
        guest.until("minikwm: repaint complete", timeout=120)

    pointer = [640, 400]

    def click(x, y):
        move(monitor, (x - pointer[0]) * scale, (y - pointer[1]) * scale)
        pointer[:] = x, y
        mouse(monitor, button=True)
        mouse(monitor, button=False)

    def select(index):
        keys(monitor, "home")
        for _ in range(index):
            keys(monitor, "down")
        keys(monitor, "ret")

    def bell(total, quiet):
        guest.pending.clear()
        text(monitor, "/data/audioprobe --bell\r")
        output = guest.until(f"controls: terminal BEL total={total} quiet={quiet}", timeout=120)
        assert "Terminal BEL from native audioprobe" in output, output
        if "minik> " not in output:
            output += guest.until("minik> ", timeout=120)
        # PTY diagnostics precede the synchronous, progressively painted frame.
        guest.until("minikwm: repaint complete", timeout=120)
        return output

    def processes():
        output = guest.command("ps")
        rows = re.findall(r"^(\d+) (\d+) (?:ready|running|waiting|zombie) ([^\n]+)$",
                          output, re.MULTILINE)
        assert rows, output
        assert sum(name.rsplit("/", 1)[-1] == "ps" for _, _, name in rows) == 1, output
        return [(int(pid), int(parent), name) for pid, parent, name in rows
                if name.rsplit("/", 1)[-1] != "ps"]

    def stop():
        guest.pending.clear()
        keys(monitor, "f10")
        guest.until("minikwm: stopped", timeout=120)
        guest.until("minik> ", timeout=120)
        reclaimed = free_pages(guest.command("mem"))
        assert reclaimed == baseline, (baseline, reclaimed)
        assert processes() == initial_processes, "desktop or native child process leaked"
        return reclaimed

    phase_ranges = []
    try:
        boot = guest.until("minik> ", timeout=120)
        initial_processes = processes()
        baseline = free_pages(guest.command("mem"))
        result["baseline_free_pages"] = baseline
        result["initial_and_recovered_processes"] = initial_processes
        if args.absent:
            output = guest.command("/data/audioprobe --master-absent")
            assert "audio-master: absent explicitly unavailable" in output, output
        else:
            assert "audio: ICH AC97 48000Hz stereo S16" in boot, boot
            send(guest, "/data/audioprobe --master")
            for index in range(6):
                guest.until(f"audio-master: phase={index} volume=", timeout=30)
                begin = wav.stat().st_size
                guest.until(f"audio-master: phase={index} drained=24000", timeout=30)
                phase_ranges.append((begin, wav.stat().st_size))
            output = guest.until("minik> ", timeout=30)
            assert "2PID, reopen, permissions, invalid and restore passed" in output, output
            output = guest.command("/data/audioprobe --denied")
            assert "unprivileged permission checks passed" in output, output
        assert free_pages(guest.command("mem")) == baseline
        assert processes() == initial_processes, "master probe child process leaked"
        master = {**result, "free_pages_after_master": baseline,
                  "processes_recovered": initial_processes}
        if not args.absent:
            raw = wav.read_bytes()
            assert raw[36:40] == b"data", "unexpected private WAV chunk layout"
            master["phase_peaks"] = master_peaks(array.array("h", raw[44:]), phase_ranges)
            master["phase_file_ranges"] = phase_ranges
            # Preserve the original completed PCM prefix with a finalized header;
            # this artifact precedes and contains no graphical/Music exercise.
            with wave.open(str(root / "master-capture.wav"), "wb") as stream:
                stream.setparams((2, 2, 48000, 0, "NONE", "not compressed"))
                stream.writeframes(raw[44:phase_ranges[-1][1]])
            master["master_capture_sha256"] = digest(root / "master-capture.wav")
        (root / "master.log").write_bytes(guest.transcript)
        (root / "master-proof.json").write_text(json.dumps(master, indent=2) + "\n")
        monitor = Monitor(root / "qmp.sock")
        send(guest, f"/data/minikwm --desktop-profile apps --scale {scale} --trace")
        guest.until("minikwm: ready", timeout=120)
        keys(monitor, "esc")
        guest.until("applications: menu=false", timeout=120)
        guest.until("minikwm: repaint complete", timeout=120)
        panel()
        idle = shot("01-control-center", lambda im:
                    label(im, "Battery: unavailable", 942, 605)
                    and label(im, "Focus", 926, 165)
                    and label(im, f"{args.cpus} CPUs | U", 906, 531)
                    and label(im, "RAM free/usable:", 906, 560, (169, 181, 201)))
        assert (idle[0], idle[1]) == (1280 * scale, 800 * scale)
        assert label(idle, "Ethernet unavailable" if args.absent else "Ethernet / 10.0.2.15",
                     906, 458)
        assert label(idle, "No interface info; Internet untested" if args.absent else
                     "RTL8139; link unknown / Internet untested", 906, 487, (169, 181, 201))
        if args.absent:
            assert label(idle, "AC97:", 906, 310, (169, 181, 201))
            guest.pending.clear()
            click(920, 356)
            read_for(guest, .5)
            assert b"controls: master" not in guest.pending, "unavailable audio must not claim success"
            keys(monitor, "esc")
            result["reclaimed_free_pages"] = stop()
            guest.halt()
        else:
            guest.pending.clear()
            click(1102, 356)
            guest.until("controls: master volume=503 muted=false", timeout=120)
            click(920, 356)
            guest.until("controls: master volume=503 muted=true", timeout=120)
            shot("02-master-muted", lambda im:
                 label(im, "System volume 50% / muted", 906, 310, (169, 181, 201)))
            click(920, 356)
            guest.until("controls: master volume=503 muted=false", timeout=120)
            click(1183, 356)
            guest.until("controls: master volume=1000 muted=false", timeout=120)
            select(6)
            guest.until("controls: master volume=900 muted=false", timeout=120)
            select(7)
            guest.until("controls: master volume=1000 muted=false", timeout=120)
            select(3)
            guest.until("applications: opened Music", timeout=120)
            keys(monitor, "spc")
            keys(monitor, "r")
            guest.until("repeat=true", timeout=120)
            keys(monitor, "meta_l", "8")
            guest.until("terminal: ready", timeout=120)
            guest.until("minik> ", timeout=120)
            bell(1, 0)
            alert = shot("03-terminal-attention", lambda im:
                         label(im, "Terminal requested attention", 926, 51, (242, 242, 245)))
            terminal = gui["terminal"]
            font = terminal["native_font"](16 * scale)
            rows = terminal["framebuffer_rows"](
                alert, "Terminal BEL from native audioprobe", font, scale=scale)
            assert rows, "native Terminal did not visibly render the real child process output"
            result["native_bel_output_framebuffer_rows"] = rows
            panel()
            click(950, 230)
            guest.until("controls: focus=Manual quiet=0", timeout=120)
            keys(monitor, "esc")
            bell(2, 1)
            panel()
            shot("04-focus-manual", lambda im:
                 label(im, "Manual / 1 quiet", 1026, 165, (169, 181, 201))
                 and label(im, "Playing / native AC97", 906, 419, (169, 181, 201)))
            focus_begin = wav.stat().st_size
            read_for(guest, 3)
            result["focus_pcm_file_range"] = [focus_begin, wav.stat().st_size]
            click(1050, 230)
            guest.until("controls: focus=Until(", timeout=120)
            keys(monitor, "esc")
            bell(3, 2)
            panel()
            shot("05-focus-one-hour", lambda im:
                 label(im, "1 hour / 2 quiet", 1026, 165, (169, 181, 201))
                 and pixel(im, 1067 * scale, 5 * scale) == (157, 190, 255))
            click(1160, 230)
            guest.until("controls: focus=Off quiet=2", timeout=120)
            keys(monitor, "esc")
            shot("06-focus-summary", lambda im:
                 label(im, "Terminal requested attention", 926, 51, (242, 242, 245)))
            bell(4, 2)
            shot("07-alerts-resumed", lambda im:
                 label(im, "Terminal requested attention", 926, 51, (242, 242, 245)))
            output = gui["command"](guest, monitor, "echo focus-input-still-live")
            assert "\nfocus-input-still-live" in output, output
            shot("09-terminal-input-output", lambda im: bool(terminal["framebuffer_rows"](
                im, "focus-input-still-live", font, scale=scale)))
            panel()
            select(2)
            guest.until("applications: opened Settings", timeout=120)
            keys(monitor, "meta_l", "right")
            guest.until("workspace: current=2", timeout=120)
            keys(monitor, "meta_l", "left")
            guest.until("workspace: current=1", timeout=120)
            guest.pending.clear()
            keys(monitor, "meta_l", "8")
            output = guest.until("applications: opened Terminal existing=true", timeout=120)
            assert "terminal: ready pid=" not in output, "workspace return replaced the shell"
            output = gui["command"](guest, monitor, "echo focus-workspace-state-retained")
            assert "\nfocus-workspace-state-retained" in output, output
            retained = shot("10-workspace-retained-terminal", lambda im:
                            bool(terminal["framebuffer_rows"](
                                im, "focus-input-still-live", font, scale=scale))
                            and bool(terminal["framebuffer_rows"](
                                im, "focus-workspace-state-retained", font, scale=scale)))
            result["workspace_retained_terminal_rows"] = {
                value: terminal["framebuffer_rows"](retained, value, font, scale=scale)
                for value in ("focus-input-still-live", "focus-workspace-state-retained")
            }
            result["reclaimed_free_pages"] = stop()
            send(guest, f"/data/minikwm --desktop-profile apps --scale {scale} --trace")
            guest.until("minikwm: ready", timeout=120)
            keys(monitor, "esc")
            guest.until("applications: menu=false", timeout=120)
            panel()
            shot("08-reopened-defaults", lambda im:
                 label(im, "Off / 0 quiet", 1026, 165, (169, 181, 201))
                 and label(im, "System volume 100%", 906, 310, (169, 181, 201)))
            result["reopened_reclaimed_free_pages"] = stop()
            guest.halt()
    finally:
        (root / "serial.log").write_bytes(guest.transcript)
        if monitor:
            monitor.close()
        guest.close()
    if not args.absent:
        with wave.open(str(wav), "rb") as stream:
            assert (stream.getframerate(), stream.getnchannels(), stream.getsampwidth()) == (48000, 2, 2)
            samples = array.array("h", stream.readframes(stream.getnframes()))
        assert wav.read_bytes()[36:40] == b"data", "unexpected WAV chunk layout"
        peaks = master_peaks(samples, phase_ranges)
        active = pcm_segment(samples, result["focus_pcm_file_range"])
        nonzero = sum(abs(value) > 100 for value in active)
        assert nonzero > 10000, "Music did not continue producing real PCM during Focus"
        result.update(master_pcm_phase_peaks=peaks, master_pcm_file_ranges=phase_ranges,
                      focus_real_music_nonzero_samples=nonzero,
                      physical_host_speakers="not verified; private guest WAV only")
    assert b"MINIK PANIC" not in guest.transcript and b"user panic:" not in guest.transcript
    (root / "proof.json").write_text(json.dumps(result, indent=2) + "\n")
    print(root / "proof.json")


if __name__ == "__main__":
    main()
