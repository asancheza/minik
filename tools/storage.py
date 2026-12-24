#!/usr/bin/env python3
"""Real reboot and safe failure tests, exclusively on private named disk images."""
import contextlib
from pathlib import Path
import runpy
import struct
import sys
import tempfile

sys.dont_write_bytecode = True
from smoke import Minik, ROOT, contains

_provision = runpy.run_path(str(ROOT / "tools/disk-image.py"))["provision"]
_upgrade = runpy.run_path(str(ROOT / "tools/upgrade-image.py"))["upgrade"]


def provision(path):
    return _provision(path, version=2)


def upgrade(source, output):
    return _upgrade(source, output, version=2)
LOG = ROOT / "build/storage-test.log"


@contextlib.contextmanager
def boot(image=None, options=""):
    guest = Minik(network=False, disk=image, disk_options=options)
    try:
        yield guest, guest.until("minik> ")
    except Exception:
        sys.stderr.write(guest.transcript.decode(errors="replace"))
        raise
    finally:
        guest.close()
        with LOG.open("ab") as log:
            log.write(guest.transcript)


def okay(guest, command):
    output = guest.command(command)
    assert output == "minik> ", (command, output)


def rejected(path, expected):
    original = path.read_bytes()
    with boot(path) as (guest, startup):
        contains(startup, "/data unavailable")
        contains(guest.command("disk"), expected)
        contains(guest.command("ls /data"), expected)
        contains(guest.command("write /data/forbidden no"), expected)
        contains(guest.command("disk flush"), expected)
        okay(guest, "write /tmp/still-usable RAM")
        contains(guest.command("cat /tmp/still-usable"), "RAMminik> ")
        guest.halt()
    assert path.read_bytes() == original, "invalid image was modified"


def body_checksum(image):
    value = 0xcbf29ce484222325
    for byte in image[512:]:
        value = ((value ^ byte) * 0x100000001b3) & ((1 << 64) - 1)
    struct.pack_into("<Q", image, 40, value)


def main():
    LOG.write_bytes(b"")
    default = ROOT / "build/minik-data.img"
    original_default = default.read_bytes() if default.exists() else None
    with tempfile.TemporaryDirectory(prefix="storage-test-", dir=ROOT / "build") as directory:
        root = Path(directory)
        disk = root / "reboot.img"
        provision(disk)
        # Exclusive provisioning must never clobber even a valid marker.
        original_marker = disk.read_bytes()
        try:
            provision(disk)
            raise AssertionError("provisioning overwrote an existing image")
        except FileExistsError:
            pass
        assert disk.read_bytes() == original_marker

        with boot(disk) as (guest, startup):
            contains(startup, "explicitly provisioned new image")
            contains(startup, "/data mounted")
            contains(guest.command("disk"), "mounted=1 readonly=0 nodes=1/32")
            contains(guest.command("ls /"), "data/")
            okay(guest, "mkdir /data/demo")
            okay(guest, "mkdir /data/demo/nested")
            okay(guest, "touch /data/demo/nested/empty")
            okay(guest, "write /data/demo/nested/note hello-from-first-boot")
            okay(guest, "write /data/demo/program.py print('persistent-script', 6 * 7)")
            okay(guest, "mkdir /data/lib")
            okay(guest, "mkdir /data/lib/persistpkg")
            okay(guest, "write /data/lib/persistpkg/__init__.py from .value import answer")
            okay(guest, "write /data/lib/persistpkg/value.py answer=84")
            package_command = (
                "python -c import sys; sys.path.append('/data/lib'); import persistpkg; "
                "print('persistent-package',persistpkg.answer,persistpkg.__file__)"
            )
            package_result = "persistent-package 84 /data/lib/persistpkg/__init__.py\n"
            contains(guest.command(package_command), package_result)
            contains(guest.command("probe storage-write"), "exact 4096-byte persistent pattern OK")
            contains(guest.command("python /data/demo/program.py"), "persistent-script 42\n")
            contains(guest.command(package_command), package_result)
            okay(guest, "echo first > /data/demo/redirect")
            okay(guest, "echo second >> /data/demo/redirect")
            contains(guest.command("cat /data/demo/redirect | wc -lc"), "2 13 -\n")
            okay(guest, "python -c f=open('/data/demo/offset','w+'); f.write('abcdef'); "
                 "f.seek(2); f.write('XY'); f.seek(8); f.write('!'); f.close()")
            okay(guest, "python -c f=open('/data/demo/offset','a'); f.seek(0); f.write('+'); f.close()")
            contains(guest.command("python -c print(repr(open('/data/demo/offset','rb').read()))"),
                     "b'abXYef\\x00\\x00!+'\n")
            okay(guest, "write /data/demo/truncated remove-these-bytes")
            okay(guest, "python -c open('/data/demo/truncated','w').close()")
            contains(guest.command("wc -c /data/demo/truncated"), "0 /data/demo/truncated\n")
            long_parent = "/data/" + "a" * 47
            okay(guest, f"mkdir {long_parent}")
            long_parent += "/" + "b" * 47
            okay(guest, f"mkdir {long_parent}")
            longest = long_parent + "/" + "c" * 26
            assert len(longest) == 128
            okay(guest, f"write {longest} exact-path-boundary")
            contains(guest.command(f"touch {longest}c"), "input too large")
            contains(guest.command("touch /data/" + "d" * 48), "invalid argument")
            okay(guest, "write /tmp/ephemeral gone-next-boot")
            contains(guest.command("cat /tmp/ephemeral"), "gone-next-bootminik> ")
            contains(guest.command("mkdir /data/demo"), "already exists")
            contains(guest.command("ls /data/demo/pattern"), "not a directory")
            contains(guest.command("cat /data/demo"), "is a directory")
            contains(guest.command("cat /data/../tmp/ephemeral"), "invalid argument")
            contains(guest.command("write /database/name forbidden"), "not found")
            contains(guest.command("disk flush"), "flush complete")
            guest.halt()

        committed = disk.read_bytes()
        assert committed[:8] == b"MINIKFS\0"
        generation = struct.unpack_from("<Q", committed, 32)[0]
        assert generation > 1
        # A wholly new QEMU instance; no state is carried in the harness.
        with boot(disk) as (guest, startup):
            assert "provisioned" not in startup
            contains(startup, "/data mounted")
            contains(guest.command("cat /data/demo/nested/note"), "hello-from-first-bootminik> ")
            contains(guest.command("ls /data/demo/nested"), "empty  0")
            contains(guest.command("cat /tmp/ephemeral"), "not found")
            contains(guest.command("probe storage-read"), "exact 4096-byte persistent pattern OK")
            contains(guest.command("python /data/demo/program.py"), "persistent-script 42\n")
            contains(guest.command(package_command), package_result)
            contains(guest.command("python -c print(repr(open('/data/demo/offset','rb').read()))"),
                     "b'abXYef\\x00\\x00!+'\n")
            contains(guest.command("cat /data/demo/redirect | wc -lc"), "2 13 -\n")
            contains(guest.command("wc -c /data/demo/truncated"), "0 /data/demo/truncated\n")
            contains(guest.command(f"cat {longest}"), "exact-path-boundaryminik> ")
            contains(guest.command("disk"), f"generation={generation} error=0")
            guest.halt()
        assert disk.read_bytes() == committed, "read-only workload changed image"

        # Test that acknowledged writes survive QEMU termination without guest halt.
        with boot(disk) as (guest, _):
            okay(guest, "write /data/acknowledged survives-no-halt")
        with boot(disk) as (guest, _):
            contains(guest.command("cat /data/acknowledged"), "survives-no-haltminik> ")
            guest.halt()
        committed = disk.read_bytes()

        with boot(disk, ",readonly=on") as (guest, startup):
            contains(startup, "/data mounted")
            contains(guest.command("disk"), "readonly=1")
            contains(guest.command("probe storage-read"), "exact 4096-byte persistent pattern OK")
            contains(guest.command(package_command), package_result)
            contains(guest.command("write /data/acknowledged forbidden"), "read-only")
            contains(guest.command("touch /data/new"), "read-only")
            contains(guest.command("python -c open('/data/acknowledged','r+')"), "OSError")
            contains(guest.command("echo forbidden > /data/acknowledged"), "read-only")
            contains(guest.command("disk flush"), "flush complete")
            guest.halt()
        assert disk.read_bytes() == committed

        with boot() as (guest, startup):
            contains(startup, "/data unavailable (error -80)")
            contains(guest.command("disk"), "storage device unavailable")
            contains(guest.command("ls /data"), "storage device unavailable")
            okay(guest, "write /tmp/no-disk boot-still-works")
            guest.halt()

        for label, offset, replacement, expected in (
            ("unknown", 0, b"UNKNOWN!", "invalid, corrupt"),
            ("version", 8, struct.pack("<I", 99), "unsupported MinikFS version"),
            ("unclean", 28, struct.pack("<I", 0), "invalid, corrupt"),
            ("payload", 2560 + 4096, b"\xff", "invalid, corrupt"),
        ):
            damaged = bytearray(committed)
            damaged[offset:offset + len(replacement)] = replacement
            path = root / f"{label}.img"
            path.write_bytes(damaged)
            rejected(path, expected)

        # Self-consistent checksums must not bypass structural/range validation.
        for label, change in (
            ("bad-length", lambda b: struct.pack_into("<I", b, 512 + 4, 4097)),
            ("parent-cycle", lambda b: struct.pack_into("<H", b, 512 + 64 + 2, 1)),
            ("bad-kind", lambda b: b.__setitem__(512 + 64, 3)),
            ("future-metadata", lambda b: b.__setitem__(512 + 64 + 56, 1)),
            ("invalid-mode", lambda b: struct.pack_into("<I", b, 2560 + 16 + 8, 0o1000)),
            ("attribute-reserved", lambda b: b.__setitem__(2560 + 12, 1)),
            ("unused-attributes", lambda b: b.__setitem__(2560 + 31 * 16, 1)),
            ("allocation-hole", lambda b: b.__setitem__(
                slice(512 + 31 * 64, 512 + 32 * 64),
                bytes([1, 1, 0, 0, 0, 0, 0, 0]) + b"z" + bytes(55))),
        ):
            damaged = bytearray(committed)
            change(damaged)
            body_checksum(damaged)
            path = root / f"{label}.img"
            path.write_bytes(damaged)
            rejected(path, "invalid, corrupt")
        for label, contents in (("blank", bytes(261 * 512)), ("short", bytes(512)),
                                ("bad-marker", b"MINIKNEW" + b"\x01" + bytes(261 * 512 - 9))):
            path = root / f"{label}.img"
            path.write_bytes(contents)
            rejected(path, "invalid, corrupt")

        # Fill exactly 31 non-root nodes without consuming RAMFS capacity.
        full = root / "full.img"
        provision(full)
        with boot(full) as (guest, _):
            for index in range(31):
                okay(guest, f"write /data/file{index:02} value-{index:02}")
            contains(guest.command("disk"), "nodes=32/32")
            contains(guest.command("touch /data/overflow"), "persistent filesystem full")
            okay(guest, "write /data/file00 overwrite-on-full")
            okay(guest, "write /tmp/separate still-free")
            guest.halt()
        with boot(full) as (guest, _):
            contains(guest.command("cat /data/file00"), "overwrite-on-fullminik> ")
            contains(guest.command("cat /data/file30"), "value-30minik> ")
            contains(guest.command("touch /data/overflow"), "persistent filesystem full")
            guest.halt()

        # Inject a real block-layer write error into an already formatted image.
        failure = root / "write-error.img"
        failure.write_bytes(committed)
        config = root / "write-error.conf"
        config.write_text('[inject-error]\nevent = "pwritev"\niotype = "write"\nerrno = "5"\n'
                          'sector = "0"\nimmediately = "on"\n')
        with boot(f"blkdebug:{config}:{failure}", ",werror=report") as (guest, startup):
            contains(startup, "/data mounted")
            output = guest.command("write /data/acknowledged must-not-succeed")
            contains(output, "storage I/O failed")
            contains(output, "no persistence acknowledged")
            contains(guest.command("disk"), "mounted=0")
            contains(guest.command("disk flush"), "storage I/O failed")
            contains(guest.command(package_command), "OSError: 81")
            okay(guest, "write /tmp/io-error RAM-still-usable")
            guest.halt()
        assert failure.read_bytes() == committed, "failed initial write changed image"

        # A payload error occurs after the dirty marker has reached disk.
        failure.write_bytes(committed)
        config.write_text('[inject-error]\nevent = "pwritev"\niotype = "write"\nerrno = "5"\n'
                          'sector = "1"\nimmediately = "on"\n')
        with boot(f"blkdebug:{config}:{failure}", ",werror=report") as (guest, startup):
            contains(startup, "/data mounted")
            contains(guest.command("write /data/acknowledged payload-fails"), "storage I/O failed")
            contains(guest.command("cat /data/acknowledged"), "storage I/O failed")
            guest.halt()
        assert struct.unpack_from("<I", failure.read_bytes(), 28)[0] == 0
        rejected(failure, "invalid, corrupt")

        # Permissions and ownership must survive wholly independent VM boots.
        permissions = root / "permissions.img"
        provision(permissions)
        with boot(permissions) as (guest, _):
            okay(guest, "mkdir /data/private")
            okay(guest, "write /data/private/note permission-bytes")
            okay(guest, "control chown 1001 77 /data/private")
            okay(guest, "control chown 1001 77 /data/private/note")
            okay(guest, "control chmod 700 /data/private")
            okay(guest, "control chmod 640 /data/private/note")
            contains(guest.command("control run 1001 77 0 cat /data/private/note"),
                     "permission-bytes")
            contains(guest.command("control run 1002 77 0 cat /data/private/note"),
                     "permission denied")
            okay(guest, "control run 1001 77 0 touch /data/private/created")
            contains(guest.command("control stat /data/private/created"),
                     "uid=1001 gid=77 mode=644")
            guest.halt()
        durable = permissions.read_bytes()
        with boot(permissions) as (guest, _):
            contains(guest.command("control stat /data/private"), "uid=1001 gid=77 mode=700")
            contains(guest.command("control stat /data/private/note"), "uid=1001 gid=77 mode=640")
            contains(guest.command("control run 1001 77 0 cat /data/private/note"),
                     "permission-bytes")
            contains(guest.command("control run 1002 77 0 ls /data/private"),
                     "permission denied")
            contains(guest.command("control run 1002 77 0 touch /data/private/no"),
                     "permission denied")
            contains(guest.command("control run 1002 77 0 control chmod 777 /data/private"),
                     "permission denied")
            contains(guest.command("control run 1002 77 0 control chown 1002 77 /data/private"),
                     "permission denied")
            guest.halt()
        assert permissions.read_bytes() == durable, "denied operations changed metadata"
        with boot(permissions, ",readonly=on") as (guest, _):
            contains(guest.command("control chmod 777 /data/private"), "read-only")
            contains(guest.command("control chown 42 42 /data/private"), "read-only")
            guest.halt()
        assert permissions.read_bytes() == durable

        # v1 has no owner table. It must remain readable and completely unchanged,
        # never silently rewritten. The offline converter writes an exclusive copy.
        legacy = bytearray(committed)
        struct.pack_into("<I", legacy, 8, 1)
        legacy[2560:2560 + 4096] = bytes(4096)
        body_checksum(legacy)
        legacy_path = root / "legacy-v1.img"
        legacy_path.write_bytes(legacy)
        with boot(legacy_path) as (guest, startup):
            contains(startup, "/data mounted (v1")
            contains(guest.command("disk"), "readonly=1")
            contains(guest.command("cat /data/demo/nested/note"), "hello-from-first-boot")
            contains(guest.command("probe storage-read"), "exact 4096-byte persistent pattern OK")
            contains(guest.command("control stat /data/demo"), "uid=0 gid=0 mode=755")
            for command in ("write /data/demo/nested/note no", "touch /data/new",
                            "control chmod 777 /data/demo", "control chown 1 1 /data/demo",
                            "echo bad >> /data/demo/nested/note"):
                contains(guest.command(command), "read-only")
            guest.halt()
        assert legacy_path.read_bytes() == legacy, "legacy image was changed"
        upgraded = root / "upgraded-v2.img"
        converted = upgrade(legacy_path, upgraded)
        assert legacy_path.read_bytes() == legacy
        assert converted[512:2560] == legacy[512:2560], "record layout/data changed"
        assert converted[2560 + 4096:] == legacy[2560 + 4096:], "file bytes changed"
        try:
            upgrade(legacy_path, upgraded)
            raise AssertionError("upgrade replaced an existing output")
        except FileExistsError:
            pass
        for invalid in (bytes(len(legacy)), committed, legacy[:512]):
            bad = root / "bad-upgrade.img"
            bad.write_bytes(invalid)
            absent = root / "must-not-create.img"
            try:
                upgrade(bad, absent)
                raise AssertionError("upgrade accepted invalid or non-v1 source")
            except ValueError:
                pass
            assert not absent.exists()
        with boot(upgraded) as (guest, startup):
            contains(startup, "/data mounted (v2")
            contains(guest.command("cat /data/demo/nested/note"), "hello-from-first-boot")
            contains(guest.command("probe storage-read"), "exact 4096-byte persistent pattern OK")
            okay(guest, "control chown 1001 77 /data/demo/nested/note")
            okay(guest, "control chmod 600 /data/demo/nested/note")
            guest.halt()
        with boot(upgraded) as (guest, _):
            contains(guest.command("control stat /data/demo/nested/note"), "uid=1001 gid=77 mode=600")
            contains(guest.command("control run 1002 77 0 cat /data/demo/nested/note"),
                     "permission denied")
            contains(guest.command("control run 1001 77 0 cat /data/demo/nested/note"),
                     "hello-from-first-boot")
            guest.halt()
        assert legacy_path.read_bytes() == legacy

        # Failed metadata commits revoke the mount just like failed content writes.
        failure.write_bytes(durable)
        config.write_text('[inject-error]\nevent = "pwritev"\niotype = "write"\nerrno = "5"\n'
                          'sector = "0"\nimmediately = "on"\n')
        with boot(f"blkdebug:{config}:{failure}", ",werror=report") as (guest, _):
            output = guest.command("control chmod 777 /data/private")
            contains(output, "storage I/O failed")
            contains(output, "no persistence acknowledged")
            contains(guest.command("control stat /data/private"), "storage I/O failed")
            guest.halt()
        assert failure.read_bytes() == durable

        # A failed device FLUSH must not produce a success-shaped response.
        failure.write_bytes(committed)
        config.write_text('[inject-error]\nevent = "flush_to_disk"\niotype = "flush"\nerrno = "5"\n'
                          'immediately = "on"\n')
        with boot(f"blkdebug:{config}:{failure}", ",werror=report") as (guest, startup):
            contains(startup, "/data mounted")
            output = guest.command("write /data/acknowledged flush-must-fail")
            contains(output, "storage I/O failed")
            assert "flush complete" not in output
            contains(guest.command("disk"), "mounted=0")
            contains(guest.command("disk flush"), "storage I/O failed")
            guest.halt()

    assert (default.read_bytes() if default.exists() else None) == original_default
    print("PASS: real virtio-blk persistence across QEMU instances, exact 4KiB binary data, "
          "persistent Python source packages/relative imports, RAMFS ephemerality, "
          "synchronous acknowledgement without halt, explicit provisioning, "
          "missing/read-only/invalid/corrupt/full disks and injected guest I/O error")


if __name__ == "__main__":
    main()
