#!/usr/bin/env python3
"""Private-image, actual-QEMU coverage for disk native ELF and streamed MinikFSv3."""
from pathlib import Path
import runpy
import struct
import subprocess
import tempfile
import threading

from commands import Http, send, frame
import storage
from smoke import ROOT, Minik, contains, free_pages

format_tools = runpy.run_path(str(ROOT / "tools/upgrade-image.py"))
upgrade = format_tools["upgrade"]
validate = format_tools["validate_image"]
checksum = format_tools["checksum"]
DATA = format_tools["DATA"]
METADATA = format_tools["METADATA"]
CAPACITY = format_tools["LARGE_CAPACITY"]
provision = runpy.run_path(str(ROOT / "tools/disk-image.py"))["provision"]


def download_checks(empty, root):
    disk = root / "download.img"
    disk.write_bytes(empty)
    http = Http()
    thread = threading.Thread(target=http.serve_forever, daemon=True)
    thread.start()
    guest = Minik(disk=disk, capture="disk-exec-test.pcap")
    try:
        guest.until("minik> ")
        url = f"http://10.0.2.2:{http.server_address[1]}/large-file"
        contains(guest.command(f"curl -o /data/download {url}"), "saved 4097 bytes")
        contains(guest.command("python -c print(open('/data/download','rb').read()==b'b'*4097)"),
                 "True\n")
        send(guest, b"explore /data\r")
        frame(guest)
        send(guest, b"\r")
        contains(frame(guest), "first 4096 bytes; truncated")
        send(guest, b"q")
        guest.until("minik> ")
        contains(guest.command(f"curl -o /data/download {url.replace('large-file', 'exact-file')}"),
                 "saved 4096 bytes")
        send(guest, b"explore /data\r")
        frame(guest)
        send(guest, b"\r")
        assert "truncated" not in frame(guest), "exact-capacity preview mislabeled"
        send(guest, b"q")
        guest.until("minik> ")
        storage.okay(guest, "python -c f=open('/data/large.py','w'); "
                     "f.write('#'+'x'*5000+'\\nprint(6*7)\\n'); f.close()")
        contains(guest.command("python /data/large.py"), "42\n")
        guest.halt()
        assert not http.errors, http.errors
    finally:
        with storage.LOG.open("ab") as log:
            log.write(guest.transcript)
        guest.close()
        http.shutdown()
        http.server_close()
        thread.join(timeout=5)


def main():
    storage.LOG = ROOT / "build/disk-exec-test.log"
    storage.LOG.write_bytes(b"")
    default = ROOT / "build/minik-data.img"
    original_default = default.read_bytes() if default.exists() else None
    subprocess.run(["make", "disk-examples"], cwd=ROOT, check=True)
    examples = ROOT / "build/disk-examples"
    release = ROOT / "target/x86_64-unknown-none/release"
    original_cat = (release / "cat").read_bytes()
    with tempfile.TemporaryDirectory(prefix="disk-exec-", dir=ROOT / "build") as directory:
        root = Path(directory)
        blank = root / "blank.img"
        provision(blank)
        with storage.boot(blank) as (guest, startup):
            contains(startup, "/data mounted (v3")
            contains(guest.command("disk"), "file_capacity=2097152")
            guest.halt()
        empty = blank.read_bytes()
        validate(empty)
        download_checks(empty, root)
        additions = [
            f"/data/cat={examples / 'cat'}",
            f"/data/c={examples / 'hello-c'}",
            f"/data/probe={examples / 'probe'}",
            f"/data/fault={examples / 'fault'}",
            f"/data/nx={examples / 'nx'}",
            f"/data/text={examples / 'text'}",
            f"/data/private/control={examples / 'control'}",
        ]
        c_elf = (examples / "hello-c").read_bytes()
        header = struct.unpack_from("<Q", c_elf, 32)[0]
        for label, change in (
            ("truncated", lambda b: b.__delitem__(slice(64, None))),
            ("overflow", lambda b: struct.pack_into("<Q", b, header + 8, (1 << 64) - 1)),
            ("wx", lambda b: struct.pack_into("<I", b, header + 4, 7)),
            ("entry", lambda b: struct.pack_into("<Q", b, 24, 0x401000)),
            ("dynamic", lambda b: struct.pack_into("<I", b, header, 3)),
            ("headers", lambda b: struct.pack_into("<Q", b, 32, (1 << 64) - 1)),
            ("overlap", lambda b: struct.pack_into("<Q", b, header + 56 + 16, 0x400000)),
            ("address", lambda b: struct.pack_into("<Q", b, header + 16, (1 << 64) - 4096)),
            ("align", lambda b: struct.pack_into("<Q", b, header + 48, 3)),
        ):
            contents = bytearray(c_elf)
            change(contents)
            path = root / label
            path.write_bytes(contents)
            additions.append(f"/data/{label}={path}")
        disk = root / "programs.img"
        upgrade(blank, disk, additions=additions)
        assert blank.read_bytes() == empty, "installer modified source"
        try:
            upgrade(blank, disk)
            raise AssertionError("installer overwrote output")
        except FileExistsError:
            pass
        # All ELF fixtures have valid filesystem checksums; rejection is the loader's job.
        with storage.boot(disk) as (guest, _):
            baseline = free_pages(guest.command("mem"))
            contains(guest.command("/data/c"), "disk-C: native static ELF\n")
            contains(guest.command("/data/cat /etc/motd"), "our own Rust kernel")
            storage.okay(guest, "/data/c > /data/redirected")
            contains(guest.command("cat /data/redirected"), "disk-C: native static ELF\n")
            contains(guest.command("probe disk-write"), "seek bounds OK")
            contains(guest.command("probe disk-life"), "quotas and inheritance OK")
            contains(guest.command("cat /data/inherited"), "inheritedminik> ")
            # A native file copied through ordinary user-space streaming I/O, not provisioning.
            storage.okay(guest, "python -c s=open('/bin/echo','rb'); d=open('/data/echo','wb'); "
                         "exec(\"b=s.read(4096)\\nwhile b:\\n d.write(b); b=s.read(4096)\"); "
                         "s.close(); d.close()")
            storage.okay(guest, "control chmod 755 /data/echo")
            contains(guest.command("/data/echo copied-native"), "copied-native\n")
            # No basename fallback: explicit path reads these bytes, not /bin/echo.
            storage.okay(guest, "write /data/echo not-an-elf")
            contains(guest.command("/data/echo forbidden"), "invalid argument")
            storage.okay(guest, "control chmod 111 /data/c")
            contains(guest.command("control run 1001 77 0 /data/c"), "disk-C: native static ELF\n")
            contains(guest.command("control run 1001 77 0 cat /data/c"), "permission denied")
            storage.okay(guest, "control chmod 644 /data/c")
            contains(guest.command("/data/c"), "permission denied")
            storage.okay(guest, "control chmod 755 /data/c")
            storage.okay(guest, "control chmod 700 /data/private")
            contains(guest.command("control run 1001 77 0 /data/private/control id"),
                     "permission denied")
            storage.okay(guest, "control chmod 711 /data/private")
            storage.okay(guest, "control chmod 111 /data/private/control")
            contains(guest.command("control run 1001 77 0 /data/private/control id"),
                     "uid=1001 gid=77 group=1")
            assert free_pages(guest.command("mem")) == baseline, "disk workload leaked frames"
            guest.halt()
        committed = disk.read_bytes()
        validate(committed)
        with storage.boot(disk) as (guest, startup):
            assert "provisioned" not in startup
            contains(guest.command("/data/c"), "disk-C: native static ELF\n")
            contains(guest.command("/data/cat /etc/motd"), "our own Rust kernel")
            contains(guest.command("probe disk-read"), "reboot exact bytes OK")
            contains(guest.command("cat /data/redirected"), "disk-C: native static ELF\n")
            contains(guest.command("control stat /data/private/control"), "mode=111")
            guest.halt()
        assert disk.read_bytes() == committed
        with storage.boot(disk, ",readonly=on") as (guest, _):
            contains(guest.command("/data/c"), "disk-C: native static ELF\n")
            contains(guest.command("probe disk-read"), "reboot exact bytes OK")
            contains(guest.command("write /data/large forbidden"), "read-only")
            contains(guest.command("control chmod 644 /data/c"), "read-only")
            guest.halt()
        assert disk.read_bytes() == committed

        # Explicit upgrade retains data, stable node IDs, UID/GID and execute-only modes.
        legacy = root / "legacy.img"
        storage.provision(legacy)
        with storage.boot(legacy) as (guest, _):
            storage.okay(guest, "write /data/note legacy-v2-retained")
            storage.okay(guest, "control chown 1001 77 /data/note")
            storage.okay(guest, "control chmod 640 /data/note")
            guest.halt()
        legacy_bytes = legacy.read_bytes()
        upgraded = root / "upgraded.img"
        upgrade(legacy, upgraded, additions=[f"/data/c={examples / 'hello-c'}"])
        assert legacy.read_bytes() == legacy_bytes
        with storage.boot(upgraded) as (guest, _):
            contains(guest.command("cat /data/note"), "legacy-v2-retained")
            contains(guest.command("control stat /data/note"), "uid=1001 gid=77 mode=640")
            contains(guest.command("/data/c"), "disk-C: native static ELF\n")
            guest.halt()
        v1 = bytearray(legacy_bytes)
        struct.pack_into("<I", v1, 8, 1)
        v1[DATA:DATA + 4096] = bytes(4096)
        struct.pack_into("<Q", v1, 40, checksum(v1[512:]))
        source_v1 = root / "v1.img"
        source_v1.write_bytes(v1)
        upgraded_v1 = root / "upgraded-v1.img"
        upgrade(source_v1, upgraded_v1, additions=[f"/data/c={examples / 'hello-c'}"])
        assert source_v1.read_bytes() == v1
        with storage.boot(upgraded_v1) as (guest, _):
            contains(guest.command("cat /data/note"), "legacy-v2-retained")
            contains(guest.command("control stat /data/note"), "uid=0 gid=0 mode=644")
            contains(guest.command("/data/c"), "disk-C: native static ELF\n")
            guest.halt()
        full = root / "full.img"
        full.write_bytes(empty)
        with storage.boot(full) as (guest, _):
            storage.okay(guest, "python -c exec(\"for i in range(31):\\n"
                         " open('/data/f'+str(i),'w').close()\")")
            contains(guest.command("touch /data/extra"), "filesystem full")
            storage.okay(guest, "write /data/f0 full-table-existing-file")
            guest.halt()
        for label, offset, replacement, expected in (
            ("content", METADATA + CAPACITY, b"\xff", "invalid, corrupt"),
            ("metadata", DATA + 8, struct.pack("<I", 0o1000), "invalid, corrupt"),
            ("dirty", 28, struct.pack("<I", 0), "invalid, corrupt"),
            ("version", 8, struct.pack("<I", 99), "unsupported MinikFS version"),
            ("length", 512 + 64 + 4, struct.pack("<I", CAPACITY + 1), "invalid, corrupt"),
        ):
            damaged = bytearray(committed)
            damaged[offset:offset + len(replacement)] = replacement
            if label in ("metadata", "length"):
                struct.pack_into("<Q", damaged, 40, checksum(damaged[512:METADATA]))
            path = root / f"{label}.img"
            path.write_bytes(damaged)
            storage.rejected(path, expected)
            absent = root / "invalid-must-not-create.img"
            try:
                upgrade(path, absent)
                raise AssertionError("installer accepted invalid source")
            except ValueError:
                pass
            assert not absent.exists()
        # Device write rejection must revoke the mount; no acknowledged success or repair.
        io = root / "io.img"
        io.write_bytes(committed)
        config = root / "write-error.conf"
        config.write_text('[inject-error]\nevent = "pwritev"\niotype = "write"\nerrno = "5"\n'
                          'sector = "0"\nimmediately = "on"\n')
        with storage.boot(f"blkdebug:{config}:{io}", ",werror=report") as (guest, _):
            contains(guest.command("write /data/large forbidden"), "storage I/O failed")
            contains(guest.command("/data/c"), "storage I/O failed")
        nodes = validate(committed)
        index = next(i for i, node in enumerate(nodes) if node and node[3] == b"/data/large")
        io.write_bytes(committed)
        config.write_text('[inject-error]\nevent = "pwritev"\niotype = "write"\nerrno = "5"\n'
                          f'sector = "{METADATA // 512 + index * CAPACITY // 512}"\n'
                          'immediately = "on"\n')
        with storage.boot(f"blkdebug:{config}:{io}", ",werror=report") as (guest, _):
            contains(guest.command("write /data/large forbidden"), "storage I/O failed")
            contains(guest.command("disk"), "mounted=0")
            guest.halt()
        assert struct.unpack_from("<I", io.read_bytes(), 28)[0] == 0
        storage.rejected(io, "invalid, corrupt")
        io.write_bytes(committed)
        config.write_text('[inject-error]\nevent = "flush_to_disk"\niotype = "flush"\nerrno = "5"\n'
                          'immediately = "on"\n')
        with storage.boot(f"blkdebug:{config}:{io}", ",werror=report") as (guest, _):
            contains(guest.command("write /data/large forbidden"), "storage I/O failed")
            contains(guest.command("/data/c"), "storage I/O failed")
            guest.halt()
        # Arm read failure only after a clean mount, then fail while loading the ELF.
        index = next(i for i, node in enumerate(nodes) if node and node[3] == b"/data/c")
        io.write_bytes(committed)
        config.write_text('[set-state]\nevent = "flush_to_disk"\nnew_state = "2"\n'
                          '[inject-error]\nevent = "read_aio"\niotype = "read"\n'
                          f'sector = "{METADATA // 512 + index * CAPACITY // 512}"\n'
                          'state = "2"\nerrno = "5"\nimmediately = "on"\n')
        with storage.boot(f"blkdebug:{config}:{io}", ",rerror=report") as (guest, _):
            contains(guest.command("disk flush"), "flush complete")
            contains(guest.command("probe disk-io"), "ELF I/O error rollback OK")
            contains(guest.command("disk"), "mounted=0")
            guest.halt()
        assert io.read_bytes() == committed
        assert (release / "cat").read_bytes() == original_cat, "debug artifact was changed"
    assert (default.read_bytes() if default.exists() else None) == original_default, \
        "default disk image was changed"
    print("PASS: disk-loaded Rust/static C, reboot, streamed large files, ELF/W^X/NX, "
          "DAC, inheritance, quota/lifecycle rollback, legacy upgrade, RO/corrupt/I/O failures")


if __name__ == "__main__":
    main()
