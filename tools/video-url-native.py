#!/usr/bin/env python3
"""Opt-in real Video URL/PS2/PCM gate; fresh private disks, never a live VM."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import runpy
import shutil
import socketserver
import ssl
import tempfile
import threading
import time
import wave

from smoke import Minik, ROOT, free_pages
from minikwm import Monitor, provision, upgrade, screenshot, send, pixel, move, mouse
from tls import FIXTURES

helpers = runpy.run_path(str(ROOT / "tools/graphical-browser.py"))
key, text = helpers["key"], helpers["text"]


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def opening_preflight():
    source = ROOT / "apps/src/wm.rs"
    launcher = ROOT / "apps/src/bin/minikwm/launcher.rs"
    menu = re.search(r"pub const APPS[^=]+=\s*\[(.*?)\];", source.read_text(), re.S)
    dock = re.search(r"pub const DOCK[^=]+=\s*\[(.*?)\];", launcher.read_text(), re.S)
    assert menu and dock, "native application/dock order missing"
    names = re.findall(r"App::(\w+)", menu[1])
    entries = re.findall(r"DockItem::(?:App\(App::(\w+)\)|(Applications|Trash))", dock[1])
    dock_names = [app or special for app, special in entries]
    assert len(names) == len(set(names)) == 22, names
    assert len(dock_names) == len(set(dock_names)) == 12, dock_names
    assert all(name in names for name in dock_names if name not in ("Applications", "Trash"))
    indices = {name: names.index(name) for name in ("Browser", "Music", "Video")}
    # Frozen 1280x800 Rust geometry; indices come from the actual source order.
    columns = 5 if len(names) > 16 else 4
    width = min(648, 1280 - 24)
    height = 104 + ((len(names) + columns - 1) // columns) * 118
    step = (width - 36) // columns
    clicks = {name: [(1280 - width) // 2 + 18 + index % columns * step + 48,
                     (800 - height) // 2 + 52 + index // columns * 118 + 40]
              for name, index in indices.items()}
    dock_step = min(76, (1280 - 24) // len(dock_names))
    dock_left = (1280 - (dock_step * len(dock_names) + 24)) // 2
    return {"retained_indices": indices, "launcher_clicks": clicks, "dock": dock_names,
            "video_dock_click": [dock_left + 12 + dock_names.index("Video") * dock_step
                                 + (dock_step - 12) // 2, 800 - 116 + 8 + 24],
            "source_sha256": {str(path.relative_to(ROOT)): digest(path)
                              for path in (source, launcher)}}


class Fixture(socketserver.ThreadingTCPServer):
    allow_reuse_address = True
    daemon_threads = True

    def __init__(self, clip, modern):
        self.clip, self.modern = clip.read_bytes(), modern.read_bytes() if modern else None
        self.requests, self.completed, self.errors = [], [], []
        self.slow = threading.Event()
        self.stop = threading.Event()
        self.context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        self.context.minimum_version = ssl.TLSVersion.TLSv1_2
        self.context.maximum_version = ssl.TLSVersion.TLSv1_2
        self.context.set_alpn_protocols(["http/1.1"])
        self.context.load_cert_chain(FIXTURES / "valid.pem", FIXTURES / "valid.key")
        super().__init__(("127.0.0.1", 0), Handler)
        self.thread = threading.Thread(target=self.serve_forever)
        self.thread.start()

    def handle_error(self, request, address):
        import sys
        self.errors.append(repr(sys.exc_info()[1]))

    def close(self):
        self.stop.set()
        self.shutdown()
        self.server_close()
        self.thread.join()


class Handler(socketserver.BaseRequestHandler):
    def handle(self):
        try:
            self.request.settimeout(5)
            with self.server.context.wrap_socket(self.request, server_side=True) as conn:
                conn.settimeout(5)
                data = bytearray()
                while b"\r\n\r\n" not in data:
                    chunk = conn.recv(1024)
                    if not chunk:
                        return
                    data.extend(chunk)
                    assert len(data) < 4096
                path = bytes(data).split(b" ")[1].decode("ascii")
                self.server.requests.append(path)
                if path in ("/slow", "/deadline"):
                    self.server.slow.set()
                    conn.sendall(b"HTTP/1.1 200 OK\r\nX-Slow: ")
                    for _ in range(500):
                        if self.server.stop.wait(0.1):
                            return
                        conn.sendall(b"x")
                    conn.sendall(b"\r\nContent-Length: 0\r\n\r\n")
                    return
                if path == "/bad":
                    conn.sendall(b"NOT HTTP\r\n\r\n")
                    return
                if path == "/eof":
                    conn.sendall(b"HTTP/1.1 200 OK\r\nContent-Length: 20\r\n\r\nshort")
                    return
                if path == "/large":
                    conn.sendall(b"HTTP/1.1 200 OK\r\nContent-Length: 1048577\r\n\r\n")
                    return
                if path == "/unsupported":
                    body = b"<html>not a playable movie</html>"
                elif path == "/clip.mpg":
                    body = self.server.clip
                elif path == "/clip.webm" and self.server.modern:
                    body = self.server.modern
                else:
                    raise AssertionError(path)
                conn.sendall(f"HTTP/1.1 200 OK\r\nContent-Length: {len(body)}\r\n"
                             "Connection: close\r\n\r\n".encode())
                for at in range(0, len(body), 997):
                    conn.sendall(body[at:at + 997])
                    time.sleep(0.002)
                self.server.completed.append(path)
        except (BrokenPipeError, ConnectionResetError, ssl.SSLError):
            # Cancellation, bounded-body rejection and negative certificates
            # legitimately close the fixture connection before its writer.
            pass


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", required=True, type=Path)
    parser.add_argument("--iso-sha256", required=True)
    parser.add_argument("--binary", required=True, type=Path,
                        help="stripped rich WM, built with this worktree's additive fixture CA")
    parser.add_argument("--probe", required=True, type=Path,
                        help="stripped existing browser-request example for same-WM memory observation")
    parser.add_argument("--clip", required=True, type=Path, help="original MPEG-1/MP2 AV fixture")
    parser.add_argument("--modern-clip", type=Path, help="optional original VP9/Opus WebM fixture")
    parser.add_argument("--evidence", required=True, type=Path)
    parser.add_argument("--cpus", required=True, type=int, choices=(2, 4))
    parser.add_argument("--no-audio", action="store_true")
    parser.add_argument("--seed", type=Path, help="verified full private seed; skips the formatter boot")
    parser.add_argument("--seed-sha256")
    parser.add_argument("--canonical-binary", type=Path,
                        help="canonical-trust WM installed as /data/minikwm-canonical in the seed")
    parser.add_argument("--public-url", help="pinned real public HTTPS WebM for canonical-trust coverage")
    parser.add_argument("--retained-clients", action="store_true",
                        help="measure real Apple/Music residency and bounded Video admission in a fresh WM")
    args = parser.parse_args()
    if args.no_audio and args.modern_clip:
        parser.error("the modern profile requires audio; use MPEG for the no-device gate")
    if args.no_audio and args.retained_clients:
        parser.error("retained Music verification requires an audio device")
    if bool(args.seed) != bool(args.seed_sha256):
        parser.error("--seed and --seed-sha256 must be supplied together")
    if bool(args.canonical_binary) != bool(args.public_url):
        parser.error("--canonical-binary and --public-url must be supplied together")
    if (args.canonical_binary or args.retained_clients) and not args.seed:
        parser.error("canonical/retained coverage requires a preverified full seed")
    openings = opening_preflight()
    root = args.evidence.resolve()
    root.mkdir(parents=True, exist_ok=False)
    assert digest(args.iso) == args.iso_sha256, "authorized read-only ISO identity mismatch"
    assert args.binary.stat().st_size <= 2 * 1024 * 1024
    for path in (args.clip, args.modern_clip):
        if path:
            assert 0 < path.stat().st_size <= 1024 * 1024
    blank, disk = root / "blank.img", root / "video.img"
    if args.seed:
        assert digest(args.seed) == args.seed_sha256
        shutil.copyfile(args.seed, disk)
    else:
        provision(blank)
        guest = Minik(iso=args.iso.resolve(), disk=blank, network=False, cpus=args.cpus)
        try:
            guest.until("minik> ", timeout=120)
            guest.halt()
        finally:
            (root / "format.log").write_bytes(guest.transcript)
            guest.close()
        additions = [f"/data/minikwm={args.binary.resolve()}",
                     f"/data/browser-request={args.probe.resolve()}",
                     f"/data/url-av.mpg={args.clip.resolve()}"]
        for name in ("mono-large.bin", "inter-gray-32.bin", "browser-sans.ttf",
                     "browser-sans-bold.ttf", "browser-serif.ttf", "browser-serif-bold.ttf"):
            additions.append(f"/data/{name}={ROOT / 'apps/assets' / name}")
        upgrade(blank, disk, additions=additions, version=4)
    server = Fixture(args.clip, args.modern_clip)
    wav = root / "guest.wav"
    sockets = tempfile.TemporaryDirectory(prefix="minik-video-url-")
    qmp_path = Path(sockets.name) / "qmp.sock"
    guest = None
    qmp = None
    results = {"cpus": args.cpus, "ram_mib": 128, "desktop_profile_pages": 2048,
               "stack_bytes": 65536, "iso_sha256": args.iso_sha256,
               "binary_sha256": digest(args.binary), "binary_bytes": args.binary.stat().st_size,
               "observer_sha256": digest(args.probe),
               "fixture_sha256": digest(args.clip), "fixture_ca_sha256": digest(FIXTURES / "ca.pem"),
               "youtube_playback": False, "cases": [], "opening_observations": [],
               "opening_preflight": openings}
    if args.retained_clients:
        results["retained_launcher_indices"] = openings["retained_indices"]
    if args.seed:
        results["seed_sha256"] = args.seed_sha256
    if args.canonical_binary:
        results["canonical_binary_sha256"] = digest(args.canonical_binary)
        results["canonical_public_url"] = args.public_url
    try:
        guest = Minik(iso=args.iso.resolve(), disk=disk, cpus=args.cpus, qmp=qmp_path,
                      capture=str(root / "network.pcap"),
                      audio=None if args.no_audio else wav)
        guest.until("minik> ", timeout=120)
        baseline = free_pages(guest.command("mem"))
        qmp = Monitor(qmp_path)
        base = f"https://10.0.2.2:{server.server_address[1]}"

        def line(prefix, timeout=90):
            guest.until(prefix, timeout=timeout)
            return prefix + guest.until("\n", timeout=timeout)

        def expect_opened(title, new=False):
            output = line("applications: opened ", timeout=60)
            results["opening_observations"].append({"expected": title, "actual": output})
            actual = output.removeprefix("applications: opened ").split(" existing=", 1)
            assert len(actual) == 2 and actual[0] == title, (title, output)
            if new:
                assert actual[1].startswith("false"), output

        def capture(name):
            guest.until("minikwm: repaint complete", timeout=90)
            return screenshot(qmp, root / f"{name}.ppm")

        def open_url(value):
            key(qmp, "ctrl", "l")
            key(qmp, "ctrl", "a")
            text(qmp, value)
            key(qmp, "ret")

        def ready_line():
            deadline = time.monotonic() + 90
            while True:
                output = line("video: ", timeout=max(1, deadline - time.monotonic()))
                assert "video: load failed (" not in output, output
                if "video: loaded " in output:
                    return output
                assert time.monotonic() < deadline, output

        def loaded(label):
            output = ready_line()
            expected = "audio=video only; audio unavailable" if args.no_audio else "audio=MP2 audio"
            assert expected in output, output
            guest.until("video: playback started", timeout=90)
            results["cases"].append({"name": label, "loaded": output})

        def close_desktop(background=False):
            key(qmp, "f10")
            if not background:
                guest.until("minik> ", timeout=90)
            deadline = time.monotonic() + 10
            while True:
                output = guest.command("mem")
                if "processes=3" in output and free_pages(output) == baseline:
                    return
                assert time.monotonic() < deadline, output
                time.sleep(0.1)

        if args.canonical_binary:
            send(guest, "/data/minikwm-canonical --desktop-profile video /data/url-av.mpg --trace")
            loaded("canonical-trust trusted local MPEG")
            open_url(args.public_url)
            if args.modern_clip:
                output = ready_line()
                assert "loaded 320x240" in output and "codec=WebM VP9/Opus" in output, output
                guest.until("video: playback started", timeout=90)
                time.sleep(0.3)
                key(qmp, "p")
                paused = line("video: state=Paused")
                trace = guest.until("minikwm: repaint complete", timeout=90)
                points = re.findall(r"video: sample time=(\d+) at=(\d+),(\d+) rgb=(\d+),(\d+),(\d+)", trace)
                assert len(points) >= 3, trace
                image = screenshot(qmp, root / "00-canonical-public-paused.ppm")
                for point in points[-3:]:
                    _, x, y, red, green, blue = map(int, point)
                    assert pixel(image, x, y) == (red, green, blue)
                key(qmp, "p")
                eof = line("video: native EOF", timeout=90)
                assert int(re.search(r"played=(\d+)", eof)[1]) == 130048, eof
                results["cases"].append({"name": "canonical production trust: real pinned public WebM",
                                         "output": output + paused + eof,
                                         "scanout_samples": points[-3:]})
            else:
                output = line("video: load failed (")
                assert "requires the opt-in modern-media build" in output, output
                capture("00-canonical-public-explicit-disabled")
                results["cases"].append({"name": "canonical production trust: public WebM codec explicitly disabled",
                                         "output": output})
            close_desktop()
            results["canonical_exact_reclaim"] = True

        send(guest, "/data/minikwm --desktop-profile video /data/url-av.mpg --trace")
        loaded("trusted local MPEG compatibility")
        time.sleep(0.3)
        key(qmp, "p")
        paused = line("video: state=Paused")
        trace = guest.until("minikwm: repaint complete", timeout=90)
        samples = re.findall(r"video: sample time=(\d+) at=(\d+),(\d+) rgb=(\d+),(\d+),(\d+)", trace)
        assert len(samples) >= 3, trace
        image = screenshot(qmp, root / "01-local-paused.ppm")
        for sample in samples[-3:]:
            _, x, y, red, green, blue = map(int, sample)
            assert pixel(image, x, y) == (red, green, blue)
        assert int(re.search(r"time=(\d+)", paused)[1]) > 0
        key(qmp, "r")
        line("video: state=Playing")
        key(qmp, "p")
        line("video: state=Paused")
        capture("02-mpeg-restart")

        open_url(base + "/clip.mpg")
        loaded("fragmented direct HTTPS complete file")
        assert "/clip.mpg" in server.completed
        eof = line("video: native EOF", timeout=60)
        if not args.no_audio:
            assert int(re.search(r"played=(\d+)", eof)[1]) > 0, eof
        results["cases"].append({"name": "real end and PCM clock", "output": eof})

        before = list(server.requests)
        open_url("https://www.youtube.com/watch?v=S9HdPi9Ikhk")
        unavailable = line("video: load failed (")
        assert "YouTube todavia no disponible" in unavailable
        image = capture("03-youtube-unavailable-not-playback")
        for sample in samples[-3:]:
            _, x, y, *_ = map(int, sample)
            assert pixel(image, x, y) == (8, 11, 18), "previous source frame survived"
        assert server.requests == before
        results["cases"].append({"name": "YouTube unavailable; old frame retired", "output": unavailable})

        for value in ("file:///data/url-av.mpg", "http://10.0.2.2/movie",
                      "https://youtube.com/watch?v=wrong"):
            open_url(value)
            output = line("video: load failed (")
            assert "video: loaded " not in output
            results["cases"].append({"name": "invalid or unauthorized URL", "output": output})
        for path in ("/bad", "/eof", "/large", "/unsupported"):
            open_url(base + path)
            output = line("video: load failed (")
            assert "video: loaded " not in output
            results["cases"].append({"name": path, "output": output})

        open_url(base + "/slow")
        assert server.slow.wait(10)
        started = time.monotonic()
        key(qmp, "esc")
        guest.until("video: URL load cancelled", timeout=5)
        results["cancel_response_ms"] = (time.monotonic() - started) * 1000
        open_url(base + "/clip.mpg")
        loaded("cancel then replace; no stale source")
        key(qmp, "p")
        line("video: state=Paused")
        capture("04-replaced-and-paused")

        open_url(base + "/deadline")
        started = time.monotonic()
        output = line("video: load failed (", timeout=40)
        assert "timeout" in output.lower() or "timed out" in output.lower(), output
        assert time.monotonic() - started < 35
        results["cases"].append({"name": "whole-request deadline despite header progress", "output": output})

        server.context.load_cert_chain(FIXTURES / "expired.pem", FIXTURES / "expired.key")
        open_url(base + "/clip.mpg")
        output = line("video: load failed (")
        assert "TLS" in output, output
        results["cases"].append({"name": "expired TLS certificate rejected", "output": output})
        server.context.load_cert_chain(FIXTURES / "valid.pem", FIXTURES / "valid.key")

        if args.modern_clip:
            open_url(base + "/clip.webm")
            output = ready_line()
            assert "codec=WebM VP9/Opus (complete file) audio=Opus audio" in output, output
            guest.until("video: playback started", timeout=90)
            time.sleep(0.3)
            key(qmp, "p")
            paused = line("video: state=Paused")
            trace = guest.until("minikwm: repaint complete", timeout=90)
            modern_samples = re.findall(r"video: sample time=(\d+) at=(\d+),(\d+) rgb=(\d+),(\d+),(\d+)", trace)
            assert len(modern_samples) >= 3, trace
            image = screenshot(qmp, root / "05-modern-paused-not-youtube.ppm")
            for sample in modern_samples[-3:]:
                _, x, y, red, green, blue = map(int, sample)
                assert pixel(image, x, y) == (red, green, blue)
            assert int(re.search(r"time=(\d+)", paused)[1]) > 0, paused
            key(qmp, "left")
            unsupported_seek = line("video: operation failed (")
            assert "Seek" in unsupported_seek, unsupported_seek
            key(qmp, "r")
            reloaded = ready_line()
            assert "codec=WebM VP9/Opus" in reloaded, reloaded
            guest.until("video: playback started", timeout=90)
            eof = line("video: native EOF", timeout=90)
            assert int(re.search(r"played=(\d+)", eof)[1]) > 0
            results["cases"].append({"name": "actual opt-in WebM pause/reload/EOF, not YouTube",
                                     "output": output + paused + unsupported_seek + reloaded + eof,
                                     "paused_scanout_samples": modern_samples[-3:]})

        server.slow.clear()
        open_url(base + "/slow")
        assert server.slow.wait(10)
        close_desktop()
        send(guest, "/data/minikwm --desktop-profile --video-file /data/url-av.mpg video /data/url-av.mpg --trace &")
        loaded("close active request and reopen")
        key(qmp, "f1")
        key(qmp, "esc")
        pointer = [640, 400]

        def click_at(x, y):
            move(qmp, x - pointer[0], y - pointer[1])
            pointer[:] = [x, y]
            mouse(qmp, button=True)
            mouse(qmp, button=False)

        def manager_pages():
            send(guest, "/data/browser-request --memory &")
            output = line("browser-memory: ")
            match = re.search(r"browser-memory: free=(\d+) processes=(\d+)", output)
            assert match and int(match[2]) == 4, output
            return int(match[1])

        click_at(120, 110)
        guest.until("video-ui: closed;", timeout=10)
        time.sleep(0.5)
        manager_baseline = manager_pages()
        click_at(*openings["video_dock_click"])
        expect_opened("Video", new=True)
        loaded("same WM desktop reopens actual Video")
        server.slow.clear()
        open_url(base + "/slow")
        assert server.slow.wait(10)
        started = time.monotonic()
        click_at(120, 110)
        guest.until("video-ui: closed;", timeout=5)
        results["same_wm_close_response_ms"] = (time.monotonic() - started) * 1000
        deadline = time.monotonic() + 10
        while True:
            retired = manager_pages()
            if retired == manager_baseline:
                break
            assert time.monotonic() < deadline, (manager_baseline, retired)
            time.sleep(0.1)
        results["same_wm_closed_free_pages"] = [manager_baseline, retired]
        click_at(*openings["video_dock_click"])
        expect_opened("Video", new=True)
        loaded("same WM reopen after active cancellation")
        close_desktop(background=True)
        if args.retained_clients:
            source = "/data/public-bear.webm" if args.modern_clip else "/data/url-av.mpg"
            send(guest, f"/data/minikwm --desktop-profile --video-file {source} apps --trace &")
            guest.until("applications: ready F1/menu; 22 actual native frontends; state retained", timeout=120)
            pointer[:] = [640, 400]

            def launch(title, initial=False):
                if not initial:
                    key(qmp, "f1")
                    guest.until("menu=true", timeout=30)
                click_at(*openings["launcher_clicks"][title])
                expect_opened(title)

            launch("Browser", initial=True)
            open_url("https://www.apple.com/")
            browser = line("browser: state HTTP=200", timeout=120)
            assert re.search(r"nodes=[1-9]\d*", browser), browser
            key(qmp, "meta_l", "right")
            launch("Music")
            key(qmp, "spc")
            music = line("music-ui: index=0 state=Some(Playing)", timeout=90)
            key(qmp, "meta_l", "left")
            held_baseline = manager_pages()
            launch("Video")
            deadline = time.monotonic() + 90
            while True:
                outcome = line("video: ", timeout=max(1, deadline-time.monotonic()))
                if "video: loaded " in outcome or "video: load failed (" in outcome:
                    break
                assert time.monotonic() < deadline
            stage = "video-load-error" if "load failed" in outcome else "video-loaded"
            vm = line(f"minikwm: vm stage={stage}")
            assert "limit=2048" in vm, vm
            if "load failed" in outcome:
                assert "-141" in outcome or "busy" in outcome.lower(), outcome
            capture("08-retained-clients-video-admission")
            click_at(120, 110)
            guest.until("video-ui: closed;", timeout=30)
            deadline = time.monotonic() + 10
            while True:
                retired = manager_pages()
                if retired == held_baseline:
                    break
                assert time.monotonic() < deadline, (held_baseline, retired)
                time.sleep(0.1)
            key(qmp, "meta_l", "right")
            key(qmp, "spc")
            line("music-ui: index=0 state=Some(Paused)")
            offset = wav.stat().st_size
            key(qmp, "spc")
            line("music-ui: index=0 state=Some(Playing)")
            time.sleep(1)
            key(qmp, "spc")
            resumed = line("music-ui: index=0 state=Some(Paused)")
            assert int(re.search(r"position=(\d+)", resumed)[1]) > 0, resumed
            results["retained_music_pcm_bytes"] = [offset, wav.stat().st_size]
            results["retained_clients"] = {
                "browser_actual_state": browser, "music_initial_state": music,
                "video_actual_outcome": outcome, "video_actual_reservations": vm,
                "exact_free_pages_after_video_close": [held_baseline, retired],
                "music_after_video": resumed, "three_app_playback_claim": False,
            }
            close_desktop(background=True)
        results["final_free_pages"] = free_pages(guest.command("mem"))
        results["baseline_free_pages"] = baseline
        guest.halt()
    finally:
        if qmp:
            qmp.socket.close()
        if guest:
            (root / "guest.log").write_bytes(guest.transcript)
            guest.close()
        server.close()
        sockets.cleanup()
        (root / "attempt.json").write_text(json.dumps({
            "complete": False, "note": "Only proof.json certifies a completed gate",
            **results, "fixture_requests": server.requests,
        }, indent=2) + "\n")
        assert digest(args.iso) == args.iso_sha256, "authorized ISO changed"
        if args.seed:
            assert digest(args.seed) == args.seed_sha256, "sealed seed changed"
    packet_bytes = (root / "network.pcap").read_bytes()
    assert b"youtube" not in packet_bytes and b"youtu" not in packet_bytes
    assert not server.errors, server.errors
    results["fixture_requests"] = server.requests
    if not args.no_audio:
        with wave.open(str(wav), "rb") as audio:
            assert audio.getnchannels() == 2 and audio.getsampwidth() == 2
            pcm = audio.readframes(audio.getnframes())
            results["wav_pcm_nonzero_bytes"] = sum(byte != 0 for byte in pcm)
            assert results["wav_pcm_nonzero_bytes"] > 1000, "guest hardware produced no PCM"
        results["wav_sha256"] = digest(wav)
        if "retained_music_pcm_bytes" in results:
            start, end = results["retained_music_pcm_bytes"]
            assert end > start
            music_pcm = wav.read_bytes()[start:end]
            assert sum(byte != 0 for byte in music_pcm) > 1000, "retained Music produced no PCM after Video admission"
    (root / "proof.json").write_text(json.dumps(results, indent=2) + "\n")
    print(root / "proof.json")


if __name__ == "__main__":
    main()
