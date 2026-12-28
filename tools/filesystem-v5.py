#!/usr/bin/env python3
"""Private native 128MiB v5 proofs; never open the normal ISO or user disk."""
import argparse
import hashlib
import os
from pathlib import Path
import runpy
import shutil
import struct
import subprocess
import sys
import tempfile

sys.dont_write_bytecode = True
from smoke import Minik, ROOT, contains
from minikfs5 import checksum, provision, record, seal, validate, read_sector, write_sector, INODES

LEGACY = runpy.run_path(str(ROOT / "tools/upgrade-image.py"))


def log(directory, label, guest):
    (directory / (label + ".log")).write_bytes(guest.transcript)


def boot(directory, label, disk, iso, commands=(), cpus=2, readonly=False, mounted=True):
    g = Minik(network=False, disk=disk, iso=iso, cpus=cpus,
              disk_options=",readonly=on" if readonly else "")
    try:
        startup = g.until("minik> ", timeout=120)
        contains(startup, "/data mounted (v5" if mounted else "/data unavailable")
        if not mounted:
            diagnostic = g.command("disk")
            contains(diagnostic, "mounted=0")
            contains(diagnostic, "generation=0")
        for command, expected in commands:
            output = g.command(command, timeout=600)
            if expected == "minik> ":
                assert output == expected, (command, output)
            else:
                contains(output, expected)
        g.halt()
    except Exception:
        sys.stderr.write(g.transcript.decode(errors="replace"))
        raise
    finally:
        g.close()
        log(directory, label, g)
    if mounted:
        with disk.open("rb") as image:
            return validate(image)


def contents(disk, path):
    with disk.open("rb") as image:
        nodes = validate(image)
        current = 0
        for part in path.split("/")[2:]:
            current = next((i for i, n in nodes.items() if not n[7] and n[1] == current
                            and n[2] == part.encode() and i), None)
            if current is None:
                return None
        b = read_sector(image, INODES + current)
        id_ = struct.unpack_from("<I", b, 16)[0]
        length = nodes[current][3]
        data = struct.unpack_from("<Q", read_sector(image, 0), 48)[0]
        result = bytearray()
        while id_:
            h = read_sector(image, data + (id_ - 1) * 8)
            result.extend(image.read(3584))
            id_ = struct.unpack_from("<I", h, 8)[0]
        return bytes(result[:length])


def main_digest(disk):
    digest = hashlib.sha256()
    with disk.open("rb") as image:
        digest.update(image.read(512))
        image.seek(INODES * 512)
        while True:
            data = image.read(64 * 1024)
            if not data:
                return digest.digest()
            digest.update(data)


def seed(directory):
    source = directory / "legacy-v1.img"
    b = bytearray(LEGACY["BYTES"])
    b[:8] = b"MINIKFS\0"
    struct.pack_into("<6I", b, 8, 1, 512, len(b) // 512, 32, 4096, 1)
    struct.pack_into("<Q", b, 32, 7)
    b[512] = 2
    struct.pack_into("<Q", b, 40, checksum(b[512:]))
    source.write_bytes(b)
    host = directory / "old.txt"
    host.write_bytes(b"O" * 1300)
    full = directory / "full.txt"
    full.write_bytes(b"B" * 3584)
    v4 = directory / "legacy-v4.img"
    LEGACY["upgrade"](source, v4, 4, [f"/data/old={host}", f"/data/full={full}"])
    converted = directory / "converted.img"
    LEGACY["upgrade"](v4, converted, 5)
    assert source.read_bytes() == b
    before = v4.read_bytes()
    try:
        LEGACY["upgrade"](v4, converted, 5)
        raise AssertionError("conversion overwrote output")
    except FileExistsError:
        pass
    assert v4.read_bytes() == before
    with converted.open("r+b") as image:
        write_sector(image, INODES + 3, record(1, 0, b"empty", mode=0o644))
        image.flush()
        os.fsync(image.fileno())
        validate(image)
    return converted, v4


def corrupt_metadata(directory, base, iso):
    disk = directory / "corrupt.img"
    original = base.read_bytes()
    data = struct.unpack_from("<Q", original, 48)[0]
    bitmap = struct.unpack_from("<Q", original, 40)[0]
    for label in ("cycle", "owner", "ordinal", "outside", "checksum", "tail-bytes",
                  "parent", "directory-cycle", "name", "mode", "leak", "unallocated", "unused"):
        damaged = bytearray(original)
        offset = (INODES + 1) * 512
        extent = data * 512
        if label in ("cycle", "owner", "ordinal", "outside"):
            at = {"cycle": 8, "owner": 12, "ordinal": 16, "outside": 8}[label]
            struct.pack_into("<I", damaged, extent + at,
                             0xffffffff if label == "outside" else 1 if label == "cycle" else 99)
            damaged[extent:extent + 512] = seal(damaged[extent:extent + 512])
        elif label == "checksum":
            damaged[extent + 512] ^= 255
        elif label == "tail-bytes":
            damaged[extent + 512 + 1301] = 1
            struct.pack_into("<Q", damaged, extent + 24,
                             checksum(damaged[extent + 512:extent + 4096]))
            damaged[extent:extent + 512] = seal(damaged[extent:extent + 512])
        elif label == "directory-cycle":
            damaged[(INODES + 2)*512:(INODES + 3)*512] = record(2, 3, b"a")
            damaged[(INODES + 3)*512:(INODES + 4)*512] = record(2, 2, b"b")
        elif label in ("parent", "name", "mode"):
            if label == "parent":
                struct.pack_into("<I", damaged, offset + 4, 1)
            elif label == "name":
                damaged[offset + 1] = 255
            else:
                struct.pack_into("<I", damaged, offset + 32, 0o1000)
            damaged[offset:offset + 512] = seal(damaged[offset:offset + 512])
        elif label == "leak":
            damaged[bitmap*512] |= 4
        elif label == "unallocated":
            damaged[bitmap*512] &= ~1
        else:
            damaged[(INODES + 4)*512 + 8] = 1
        disk.write_bytes(damaged)
        boot(directory, "corrupt-" + label, disk, iso, mounted=False)
        assert disk.read_bytes() == damaged, (label, "corrupt mount modified image")
    print("v5: 13 real corrupt metadata/extent mounts rejected without writes")


def kill(directory, label, disk, iso, phase, command=None):
    g = Minik(network=False, disk=disk, iso=iso)
    try:
        if command:
            contains(g.until("minik> ", timeout=120), "/data mounted (v5")
            g.process.stdin.write(command.encode() + b"\r")
            g.process.stdin.flush()
        g.until("minikfs: crash checkpoint " + phase, timeout=120)
        g.process.kill()
        g.process.wait(timeout=5)
    except Exception:
        sys.stderr.write(g.transcript.decode(errors="replace"))
        raise
    finally:
        g.close()
        log(directory, label, g)


def build(directory, phase):
    iso = directory / (phase + ".iso")
    env = dict(os.environ, CARGO_BUILD_JOBS="2",
               CARGO_TARGET_DIR=str(ROOT / "build/v5-target"),
               MINIK_FS_CRASH_PHASE=phase)
    path = directory / (phase + "-build.log")
    with path.open("wb") as output:
        result = subprocess.run(["make", "-j2", "image", f"ISO={iso}",
                                 f"ISO_ROOT={directory / 'iso-root'}",
                                 "OUT=build/v5-target/x86_64-unknown-none/release",
                                 "EMBEDDED_USER_DIR=build/v5-embedded",
                                 "MICROPYTHON_BUILD=/work/build/v5-micropython"],
                                cwd=ROOT, env=env, stdout=output, stderr=subprocess.STDOUT)
    if result.returncode:
        sys.stderr.write(path.read_text(errors="replace"))
        raise RuntimeError("private crash build failed")
    return iso


def crash(directory, normal):
    base, _ = seed(directory)
    operations = {
        "create": ("touch /data/new", "/data/new", None, b""),
        "allocate": ("write /data/empty payload", "/data/empty", b"", b"payload"),
        "append-allocate": ("python -c f=open('/data/full','a'); f.write('tail'); f.close()",
                            "/data/full", b"B"*3584, b"B"*3584+b"tail"),
        "overwrite": ("python -c f=open('/data/old','r+'); f.seek(5); f.write('rewrite'); f.close()",
                      "/data/old", b"O" * 1300, b"O" * 5 + b"rewrite" + b"O" * 1288),
        "rename": ("probe fs-rename", "/data/new", None, b"O" * 1300),
        "shrink": ("probe fs-v5-cut-shrink", "/data/old", b"O"*1300, b"O"*100),
        "free": ("probe fs-v5-cut-free", "/data/old", b"O"*1300, b""),
        "chmod": ("control chmod 600 /data/old", "/data/old", b"O"*1300, b"O"*1300),
    }
    phases = ("v5-journal-write", "v5-staged", "v5-commit", "v5-main-write", "v5-applied", "v5-cleared")
    cuts = 0
    recovery = directory / "recovery.img"
    disk = directory / "cut.img"
    before = main_digest(base)
    completed = {}
    for name, (command, _, _, _) in operations.items():
        shutil.copyfile(base, disk)
        boot(directory, name + "-ack", disk, normal, [(command, "minik> ")])
        completed[name] = main_digest(disk)
        assert completed[name] != before, (name, "acknowledged operation did not change main state")
    for phase in phases:
        iso = build(directory, phase)
        for name, (command, path, old, new) in operations.items():
            shutil.copyfile(base, disk)
            kill(directory, name + "-" + phase, disk, iso, phase, command)
            if name == "allocate" and phase == "v5-commit":
                shutil.copyfile(disk, recovery)
            boot(directory, name + "-" + phase + "-reboot", disk, normal)
            actual = contents(disk, path)
            expected_digest = before if phase in ("v5-journal-write", "v5-staged") else completed[name]
            assert main_digest(disk) == expected_digest, (name, phase, "main image is not the exact old/new transaction")
            if phase in ("v5-journal-write", "v5-staged"):
                assert actual == old, (name, phase, "unpublished journal changed main")
            else:
                assert actual == new, (name, phase, "committed redo not recovered")
            if name == "chmod":
                with disk.open("rb") as image:
                    nodes = validate(image)
                    assert nodes[1][6] == (0o755 if phase in ("v5-journal-write", "v5-staged") else 0o600)
            cuts += 1
        print(f"{phase}: {len(operations)} real SIGKILL operations recovered exactly", flush=True)
    for phase in ("v5-recovery-write", "v5-recovery-applied"):
        iso = build(directory, phase)
        shutil.copyfile(recovery, disk)
        kill(directory, phase, disk, iso, phase)
        boot(directory, phase + "-retry", disk, normal)
        assert contents(disk, "/data/empty") == b"payload"
        assert main_digest(disk) == completed["allocate"], "second-cut replay changed main state"
        cuts += 1
    for label in ("readonly-pending", "bad-marker", "bad-journal-data", "journal-target",
                  "padding-target", "bad-redo-inode", "bad-redo-allocation", "bad-redo-extent"):
        shutil.copyfile(recovery, disk)
        if label != "readonly-pending":
            with disk.open("r+b") as image:
                if label == "bad-journal-data":
                    image.seek(2 * 512 + 5)
                    b = image.read(1)
                    image.seek(2 * 512 + 5)
                    image.write(bytes([b[0] ^ 255]))
                elif label.startswith("bad-redo-"):
                    marker = bytearray(read_sector(image, 1))
                    header = read_sector(image, 0)
                    bitmap = struct.unpack_from("<Q", header, 40)[0]
                    data = struct.unpack_from("<Q", header, 48)[0]
                    target = (INODES + 3 if label == "bad-redo-inode" else bitmap
                              if label == "bad-redo-allocation" else data + 16)
                    count = struct.unpack_from("<I", marker, 8)[0]
                    ordinal = next(i for i in range(count)
                                   if struct.unpack_from("<Q", marker, 16+i*16)[0] == target)
                    staged = bytearray(read_sector(image, 2+ordinal))
                    if label == "bad-redo-inode":
                        staged[1] = 255
                        seal(staged)
                    elif label == "bad-redo-allocation":
                        staged[0] &= ~4
                    else:
                        struct.pack_into("<I", staged, 12, 99)
                        seal(staged)
                    write_sector(image, 2+ordinal, staged)
                    struct.pack_into("<Q", marker, 24+ordinal*16, checksum(staged))
                    write_sector(image, 1, seal(marker))
                else:
                    marker = bytearray(read_sector(image, 1))
                    if label == "bad-marker":
                        marker[504] ^= 255
                    else:
                        target = (struct.unpack_from("<Q", read_sector(image, 0), 48)[0]-1
                                  if label == "padding-target" else 1)
                        struct.pack_into("<Q", marker, 16, target)
                        seal(marker)
                    write_sector(image, 1, marker)
        before = disk.read_bytes()
        boot(directory, label, disk, normal, readonly=label == "readonly-pending", mounted=False)
        assert disk.read_bytes() == before, "invalid recovery modified the disk"
    print(f"v5 crash: {cuts} real power cuts, second-cut replay, eight no-write rejection controls OK")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", type=Path, required=True)
    parser.add_argument("--crash", action="store_true")
    args = parser.parse_args()
    if args.iso.resolve() == (ROOT / "build/minik.iso").resolve():
        parser.error("a private ISO is required")
    with tempfile.TemporaryDirectory(prefix="v5-proof-", dir=ROOT / "build") as temporary:
        directory = Path(temporary)
        if args.crash:
            crash(directory, args.iso)
        else:
            for cpus in (2, 4):
                collision = directory / f"no-replace-{cpus}.img"
                provision(collision)
                boot(directory, f"no-replace-{cpus}", collision, args.iso,
                     [("probe fs-disk", "atomic no-replace collision/move/restore/contenders OK"),
                      ("write /data/ack retained", "minik> ")],
                     cpus=cpus)
                before = collision.read_bytes()
                boot(directory, f"no-replace-readonly-{cpus}", collision, args.iso,
                     [("probe fs-no-replace-unsupported readonly",
                       "no-replace unsupported/readonly unchanged OK")],
                     cpus=cpus, readonly=True)
                assert collision.read_bytes() == before, "readonly no-replace modified disk"
            disk = directory / "capacity.img"
            provision(disk)
            boot(directory, "namespace", disk, args.iso, [
                ("probe fs-disk", "filesystem rename/unlink/cwd/leases/resources OK"),
                ("probe fs-permissions", "filesystem ancestor DAC OK"),
                ("probe fs-v5-dac", "persistent ancestor/read/create/unlink/rename/cwd DAC OK"),
                ("probe fs-v5-write", "40 nodes, 2105345 patterned bytes")], cpus=1)
            assert len(contents(disk, "/data/large")) == 2110348
            original = disk.read_bytes()
            for cpus in (1, 2, 4):
                nodes = boot(directory, f"read-{cpus}", disk, args.iso,
                             [("probe fs-v5-read", "2105345 patterned bytes")], cpus=cpus, readonly=True)
                assert sum(not n[7] for n in nodes.values()) == 42
                assert disk.read_bytes() == original, "read-only reboot changed image"
            boot(directory, "resize", disk, args.iso,
                 [("probe fs-v5-resize", "shrink/grow/delete/reuse exact zero contents OK")], cpus=4)
            assert contents(disk, "/data/large") is None
            assert contents(disk, "/data/reused") == b"reused-block"
            with disk.open("rb") as image:
                h = read_sector(image, 0)
                bitmap = struct.unpack_from("<Q", h, 40)[0]
                assert read_sector(image, bitmap)[0] == 1, "freed physical block 1 was not reused"
            converted, v4 = seed(directory)
            corrupt_metadata(directory, converted, args.iso)
            boot(directory, "converted", converted, args.iso, [("cat /data/old", "O" * 100)])
            before = v4.read_bytes()
            g = Minik(network=False, disk=v4, iso=args.iso)
            try:
                contains(g.until("minik> "), "/data mounted (v4")
                contains(g.command("cat /data/old"), "O" * 100)
                g.halt()
            finally:
                g.close()
                log(directory, "v4-compatibility", g)
            assert v4.read_bytes() == before, "legacy mount modified v4"
            small = directory / "bounded.img"
            provision(small, size=1024*1024, nodes=64)
            boot(directory, "capacity-bounds", small, args.iso,
                 [("probe fs-v5-boundary", "capacity short write, disk-full, validated resize bounds and reuse OK")])
            assert contents(small, "/data/second") == b"reused"
            boundary = directory / "bitmap-boundary.img"
            provision(boundary, size=(18 + 69 + 4097 * 8) * 512, nodes=69)
            boot(directory, "bitmap-alignment", boundary, args.iso, [("disk", "nodes=1/69")])
            print("v5: >32 nodes, 2110348 exact bytes, 1/2/4-CPU readonly reboots, "
                  "streaming resource baseline, namespace/OFD/DAC, atomic no-replace 2/4 CPUs, "
                  "grow/shrink/delete/physical reuse, v4 copy compatibility OK")
        report = ROOT / ("build/v5-crash-proof.log" if args.crash else "build/v5-native-proof.log")
        with report.open("wb") as output:
            for path in sorted(directory.glob("*.log")):
                if not path.name.endswith("-build.log"):
                    output.write(path.name.encode() + b"\n" + path.read_bytes() + b"\n")


if __name__ == "__main__":
    main()
