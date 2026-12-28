#!/usr/bin/env python3
"""Compare recovered cursor/artwork using real private QEMU framebuffers and PS/2."""
import argparse
import hashlib
import json
from pathlib import Path
import tempfile

from minikwm import Monitor, provision, upgrade, screenshot, send, key, mouse, move, pixel
from smoke import Minik, ROOT, free_pages


ICONS = [
    ("Calculator", 15, 0x353740),
    ("Office", 16, 0xffcf68),
    ("Messages", 17, 0x237966),
    ("Text Editor", 18, 0xffcd6b),
    ("Disk Utility", 19, 0x7d91a9),
    ("App Monitor", 20, 0x76e9be),
    ("Preview", 21, 0x5c82a6),
]


def region(image, scale, x, y, width, height):
    stride, rows, data = image
    width = min(width, stride // scale - x)
    height = min(height, rows // scale - y)
    return b"".join(data[(row * stride + x * scale) * 3:
                        (row * stride + (x + width) * scale) * 3]
                    for row in range(y * scale, (y + height) * scale))


def color_count(data, color):
    rgb = color.to_bytes(3, "big")
    return sum(data[index:index + 3] == rgb for index in range(0, len(data), 3))


def settled(guest, monitor, path, predicate):
    for _ in range(16):
        image = screenshot(monitor, path)
        if predicate(image):
            return image
        guest.until("minikwm: repaint complete", timeout=120)
    raise AssertionError(f"native framebuffer did not settle: {path}")


def tip(image, point, scale, recovered):
    color = pixel(image, point[0] * scale, point[1] * scale)
    if not recovered:
        return color == (244, 248, 255)
    if point[0] + 2 < 1280 and point[1] + 5 < 800:
        return pixel(image, (point[0] + 2) * scale, (point[1] + 5) * scale) == (8, 9, 12)
    return color != (255, 255, 255) and all(
        a >= b for a, b in zip(color, (180, 185, 190)))


def capture(iso, binary, root, cpus, scale, recovered):
    root.mkdir()
    blank, disk = root / "blank.img", root / "data.img"
    provision(blank)
    video = ("-vga", "none", "-device", "VGA,vgamem_mb=32") if scale == 2 else ()
    guest = Minik(iso=iso, disk=blank, network=False, cpus=cpus, qemu_args=video)
    try:
        boot = guest.until("minik> ", timeout=120)
        assert f"display: Limine {1280 * scale}x{800 * scale} " in boot
        guest.halt()
    finally:
        (root / "format.log").write_bytes(guest.transcript)
        guest.close()
    additions = [f"/data/minikwm={binary}"]
    for name in ["mono-large.bin", "inter-gray-32.bin", "earthrise.mwp"]:
        additions.append(f"/data/{name}={ROOT / 'apps/assets' / name}")
    upgrade(blank, disk, version=5, additions=additions)
    guest = Minik(iso=iso, disk=disk, network=False, cpus=cpus,
                  qmp=root / "qmp.sock", qemu_args=video)
    monitor = None
    try:
        guest.until("minik> ", timeout=120)
        baseline = free_pages(guest.command("mem"))
        send(guest, f"/data/minikwm apps --desktop-profile --scale {scale} --trace")
        guest.until("minikwm: ready", timeout=120)
        monitor = Monitor(root / "qmp.sock")
        applications = settled(
            guest, monitor, root / "applications.ppm",
            lambda image: tip(image, (640, 400), scale, recovered))
        assert applications[:2] == (1280 * scale, 800 * scale)
        artwork = {}
        for name, index, color in ICONS:
            data = region(applications, scale, 363 + index % 5 * 122,
                          111 + index // 5 * 118, 52, 52)
            artwork[name] = {
                "sha256": hashlib.sha256(data).hexdigest(),
                "signature_pixels": color_count(data, color),
            }
            if recovered:
                assert artwork[name]["signature_pixels"] >= 4 * scale * scale, name
        distinct = len({icon["sha256"] for icon in artwork.values()})
        assert distinct == (7 if recovered else 1), artwork
        move(monitor, 160 * scale, -120 * scale)
        cleared = settled(
            guest, monitor, root / "applications-cleared.ppm",
            lambda image: tip(image, (800, 280), scale, recovered))

        # A local, empty Browser provides a genuine white page without a request.
        key(monitor, "home")
        key(monitor, "right")
        key(monitor, "right")
        key(monitor, "ret")
        guest.until("applications: opened Browser", timeout=120)
        move(monitor, -200 * scale, 20 * scale)
        light = settled(
            guest, monitor, root / "cursor-light.ppm",
            lambda image: tip(image, (600, 300), scale, recovered)
            and pixel(image, 630 * scale, 300 * scale) == (255, 255, 255))
        move(monitor, 0, -190 * scale)
        title = settled(
            guest, monitor, root / "browser-title.ppm",
            lambda image: tip(image, (600, 110), scale, recovered))
        title_color = pixel(title, 800 * scale, 110 * scale)
        mouse(monitor, button=True)
        mouse(monitor, 20 * scale, 20 * scale)
        dragged = settled(
            guest, monitor, root / "browser-dragged.ppm",
            lambda image: tip(image, (620, 130), scale, recovered)
            and pixel(image, 820 * scale, 130 * scale) == title_color)
        mouse(monitor, button=False)
        assert color_count(region(dragged, scale, 600, 300, 18, 28), 0xffffff) == 18 * 28 * scale * scale

        previous, corners = (620, 130), []
        for index, point in enumerate([(1279, 799), (0, 799), (0, 0), (1279, 0)]):
            move(monitor, (point[0] - previous[0]) * scale,
                 (point[1] - previous[1]) * scale)
            frame = settled(
                guest, monitor, root / f"cursor-corner-{index}.ppm",
                lambda image: tip(image, point, scale, recovered))
            corners.append(region(frame, scale, *previous, 18, 28))
            previous = point
        key(monitor, "f10")
        guest.until("minikwm: stopped", timeout=120)
        guest.until("minik> ", timeout=120)
        reclaimed = free_pages(guest.command("mem"))
        assert reclaimed == baseline, (baseline, reclaimed)
        guest.halt()
        return applications, cleared, light, corners, {
            "baseline_free_pages": baseline, "reclaimed_free_pages": reclaimed,
            "artwork": artwork, "browser_keyboard_open": True,
            "native_drag": True, "light_cursor_damage_cleared": True,
        }
    finally:
        (root / "serial.log").write_bytes(guest.transcript)
        if monitor:
            monitor.close()
        guest.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", type=Path, required=True)
    parser.add_argument("--baseline", type=Path, required=True)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--cpus", type=int, choices=(2, 4), default=2)
    parser.add_argument("--scale", type=int, choices=(1, 2), default=1)
    parser.add_argument("--evidence", type=Path, default=ROOT / "build/visual-recovery")
    args = parser.parse_args()
    assert args.binary.stat().st_size <= 2 * 1024 * 1024
    args.evidence.mkdir(parents=True, exist_ok=True)
    root = Path(tempfile.mkdtemp(prefix=f"native-{args.scale}-{args.cpus}-",
                                dir=args.evidence)).resolve()
    before, cleared_before, light_before, corners_before, old = capture(
        args.iso.resolve(), args.baseline.resolve(), root / "before",
        args.cpus, args.scale, False)
    after, cleared_after, light_after, corners_after, new = capture(
        args.iso.resolve(), args.binary.resolve(), root / "after",
        args.cpus, args.scale, True)
    counts = {}
    for label, old_image, new_image, point in [
        ("dark", before, after, (640, 400)),
        ("light", light_before, light_after, (600, 300)),
    ]:
        old_count = color_count(region(old_image, args.scale, *point, 18, 28), 0x14202a)
        new_count = color_count(region(new_image, args.scale, *point, 18, 28), 0x08090c)
        assert new_count >= 2 * old_count > 0, (label, old_count, new_count)
        counts[label] = {"before": old_count, "after": new_count}
    assert region(cleared_before, args.scale, 640, 400, 18, 28) == region(
        cleared_after, args.scale, 640, 400, 18, 28), "dark cursor damage"
    assert corners_before == corners_after, "clipped cursor left stale pixels"
    result = {
        "cpus": args.cpus, "scale": args.scale, "before": old, "after": new,
        "cursor_dark_pixels": counts, "clipped_damage_cleared": True,
        "baseline_sha256": hashlib.sha256(args.baseline.read_bytes()).hexdigest(),
        "binary_sha256": hashlib.sha256(args.binary.read_bytes()).hexdigest(),
        "iso_sha256": hashlib.sha256(args.iso.read_bytes()).hexdigest(),
    }
    (root / "evidence.json").write_text(json.dumps(result, indent=2) + "\n")
    print(f"PASS native visual recovery scale={args.scale} cpus={args.cpus}\nEvidence: {root}")


if __name__ == "__main__":
    main()
