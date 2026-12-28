#!/usr/bin/env python3
"""Offline v5 format/conversion failure and extent validation cases."""
from pathlib import Path
import hashlib
import runpy
import struct
import tempfile
import unittest

from minikfs5 import provision, validate, seal, checksum, layout, INODES

LEGACY = runpy.run_path(str(Path(__file__).with_name("upgrade-image.py")))


class Format(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.root = Path(self.temp.name)
        self.addCleanup(self.temp.cleanup)

    def source(self):
        b = bytearray(LEGACY["BYTES"])
        b[:8] = b"MINIKFS\0"
        struct.pack_into("<6I", b, 8, 1, 512, len(b)//512, 32, 4096, 1)
        struct.pack_into("<Q", b, 32, 7)
        b[512] = 2
        struct.pack_into("<Q", b, 40, checksum(b[512:]))
        path = self.root / "v1.img"
        path.write_bytes(b)
        return path, b

    def test_exclusive_and_quota(self):
        path = self.root / "v5.img"
        provision(path, 1024*1024, 256)
        with path.open("rb") as image:
            self.assertEqual(len(validate(image)), 1)
        before = path.read_bytes()
        with self.assertRaises(FileExistsError):
            provision(path)
        self.assertEqual(path.read_bytes(), before)
        link = self.root / "dangling"
        link.symlink_to(self.root / "missing")
        with self.assertRaises(FileExistsError):
            provision(link)
        for quota in (32, 65537):
            with self.assertRaises(ValueError):
                provision(self.root / str(quota), nodes=quota)
            self.assertFalse((self.root / str(quota)).exists())
        for quota in (64, 69, 128, 256):
            for blocks in (4095, 4096, 4097):
                size = (18+quota+blocks*8)*512
                sectors, bitmap, data, count = layout(size, quota)
                self.assertLessEqual(data+count*8, sectors)
                self.assertEqual(data, ((bitmap+(count+4095)//4096+7)//8)*8)
                larger_start = ((bitmap+(count+1+4095)//4096+7)//8)*8
                self.assertGreater(larger_start+(count+1)*8, sectors)
                path = self.root / f"boundary-{quota}-{blocks}"
                provision(path, size, quota)
                with path.open("rb") as image:
                    validate(image)

    def test_streamed_copy_large_additions(self):
        source, before = self.source()
        large = self.root / "large"
        large.write_bytes(bytes(range(256)) * 12289)
        output = self.root / "v5.img"
        additions = [f"/data/large={large}"] + [f"/data/n{i}={large}" for i in range(40)]
        # Capacity failure must remove only the newly created incomplete output.
        with self.assertRaises(ValueError):
            LEGACY["upgrade"](source, output, 5, additions, size=1024*1024)
        self.assertFalse(output.exists())
        LEGACY["upgrade"](source, output, 5, [f"/data/large={large}"], size=8*1024*1024)
        self.assertEqual(source.read_bytes(), before)
        with output.open("rb") as image:
            nodes = validate(image)
            self.assertGreater(nodes[1][3], 2*1024*1024)
            self.assertEqual(nodes[1][4:7], (0, 0, 0o755))
        with self.assertRaises(FileExistsError):
            LEGACY["upgrade"](source, output, 5)
        small = self.root / "small"
        small.write_bytes(b"small")
        many = self.root / "many.img"
        LEGACY["upgrade"](source, many, 5, [f"/data/many/n{i}={small}" for i in range(40)],
                          size=1024*1024, nodes=64)
        with many.open("rb") as image:
            copied = validate(image)
            self.assertEqual(len(copied), 42)
            self.assertGreater(max(copied), 32)
        # Dirty and unsupported sources are rejected before creating an output.
        for label, at, value in (("dirty", 28, 0), ("unsupported", 8, 99)):
            damaged = bytearray(before)
            struct.pack_into("<I", damaged, at, value)
            path = self.root / label
            path.write_bytes(damaged)
            destination = self.root / (label+".out")
            with self.assertRaises(ValueError):
                LEGACY["upgrade"](path, destination, 5)
            self.assertFalse(destination.exists())
            self.assertEqual(path.read_bytes(), damaged)

    def test_corrupt_graphs(self):
        source, _ = self.source()
        host = self.root / "contents"
        host.write_bytes(b"A"*4000)
        valid = self.root / "valid.img"
        LEGACY["upgrade"](source, valid, 5, [f"/data/file={host}"], size=1024*1024)
        original = valid.read_bytes()
        data = struct.unpack_from("<Q", original, 48)[0]
        bitmap = struct.unpack_from("<Q", original, 40)[0]
        cases = ("cycle", "owner", "ordinal", "outside", "checksum", "tail", "parent", "name",
                 "leak", "unallocated", "pending", "root", "unused", "padding")
        for case in cases:
            with self.subTest(case=case):
                bad = bytearray(original)
                inode = INODES*512+512
                extent = data*512
                if case in ("cycle", "owner", "ordinal", "outside"):
                    at = {"cycle": 8, "owner": 12, "ordinal": 16, "outside": 8}[case]
                    struct.pack_into("<I", bad, extent+at, 0xffffffff if case=="outside" else 1 if case=="cycle" else 99)
                    bad[extent:extent+512] = seal(bad[extent:extent+512])
                elif case=="checksum":
                    bad[extent+512] ^= 1
                elif case=="tail":
                    struct.pack_into("<I",bad,inode+20,1)
                    bad[inode:inode+512] = seal(bad[inode:inode+512])
                elif case=="parent":
                    struct.pack_into("<I",bad,inode+4,1)
                    bad[inode:inode+512] = seal(bad[inode:inode+512])
                elif case=="name":
                    bad[inode+1]=255
                    bad[inode:inode+512] = seal(bad[inode:inode+512])
                elif case=="leak":
                    bad[bitmap*512] |= 4
                elif case=="unallocated":
                    bad[bitmap*512] &= ~1
                elif case=="pending":
                    bad[512]=1
                elif case=="root":
                    bad[INODES*512]=0
                elif case=="unused":
                    bad[(INODES+3)*512+7]=1
                else:
                    bad[bitmap*512+511]=128
                path = self.root / case
                path.write_bytes(bad)
                with path.open("rb") as image, self.assertRaises(ValueError):
                    validate(image)
                self.assertEqual(path.read_bytes(), bad)

    def test_gallery_payload_verification(self):
        helpers = runpy.run_path(str(Path(__file__).with_name("finished-apps.py")))
        source, _ = self.source()
        payload = self.root / "payload"
        payload.write_bytes(bytes(range(256)) * 19)
        item = dict(destination="/data/assets/example", bytes=payload.stat().st_size,
                    sha256=hashlib.sha256(payload.read_bytes()).hexdigest())
        startup = self.root / "startup"
        startup.write_bytes(b"/data/minikwm --desktop-profile apps\n")
        for version in (4, 5):
            with self.subTest(version=version):
                output = self.root / f"gallery-{version}.img"
                LEGACY["upgrade"](source, output, version, [
                    f"/data/assets/example={payload}", f"/data/desktop-startup={startup}"])
                before = hashlib.sha256(output.read_bytes()).hexdigest()
                result = helpers["verify_payloads"](output, [item])
                self.assertEqual(result["disk_format"], version)
                self.assertTrue(result["persistent_autoboot"])
                self.assertGreaterEqual(result["initial_free_nodes"], 8)
                for invalid in (dict(item, bytes=item["bytes"] + 1),
                                dict(item, sha256="0" * 64)):
                    with self.assertRaises(AssertionError):
                        helpers["verify_payloads"](output, [invalid])
                self.assertEqual(hashlib.sha256(output.read_bytes()).hexdigest(), before)
        with self.assertRaises(ValueError):
            helpers["verify_payloads"](source, [item])

    def test_gallery_preserves_node_reserve(self):
        helpers = runpy.run_path(str(Path(__file__).with_name("finished-apps.py")))
        source, _ = self.source()
        empty = self.root / "empty"
        empty.write_bytes(b"")
        for version, capacity in ((4, 32), (5, 64)):
            for autoboot, reserve in ((False, 9), (True, 8)):
                for exhausted in (False, True):
                    with self.subTest(version=version, autoboot=autoboot, exhausted=exhausted):
                        additions = [f"/data/desktop-startup={empty}"] if autoboot else []
                        count = capacity - 1 - int(autoboot) - reserve + int(exhausted)
                        additions += [f"/data/f{i}={empty}" for i in range(count)]
                        output = self.root / f"reserve-{version}-{autoboot}-{exhausted}.img"
                        LEGACY["upgrade"](source, output, version, additions, nodes=capacity)
                        if exhausted:
                            with self.assertRaisesRegex(AssertionError, f"data nodes: {reserve - 1}"):
                                helpers["verify_payloads"](output, [])
                        else:
                            result = helpers["verify_payloads"](output, [])
                            self.assertEqual(result["initial_free_nodes"], reserve)


if __name__ == "__main__":
    unittest.main()
