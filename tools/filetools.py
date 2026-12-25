#!/usr/bin/env python3
"""Actual native file utilities in disposable v4-backed 128MiB QEMU."""
import io
import runpy
import re
import sys
import tarfile
import tempfile
from pathlib import Path

sys.dont_write_bytecode = True
from smoke import Minik, ROOT, USER_ELFS, contains, free_pages

provision = runpy.run_path(str(ROOT / "tools/disk-image.py"))["provision"]
validate = runpy.run_path(str(ROOT / "tools/upgrade-image.py"))["validate_image"]
upgrade = runpy.run_path(str(ROOT / "tools/upgrade-image.py"))["upgrade"]
TOOLS = ("cp", "mv", "rm", "find", "diff", "hexdump", "tar")
# A private 128MiB v4 boot measured 44.7s on the shared ARM host.
BOOT_TIMEOUT = 120


class FileGuest(Minik):
    def command(self, command, timeout=120):
        command = re.sub(
            r"(^|\|\s+)(" + "|".join(TOOLS) + r")(?=\s|$)",
            lambda match: match[1] + "/data/bin/" + match[2], command)
        return super().command(command, timeout)


def command(guest, text):
    output = guest.command(text, timeout=120)
    assert output == "minik> ", (text, output)


def python(guest, source):
    return guest.command("python -c " + source, timeout=120)


def equal(guest, a, b):
    command(guest, f"diff {a} {b}")
    contains(python(guest, f"f=open('{a}','rb'); g=open('{b}','rb'); exec(\"while True:\\n a=f.read(4096); b=g.read(4096); assert a==b\\n if not a: break\"); f.close(); g.close(); print('exact')"), "exact\n")


def upload(guest, path, data):
    command(guest, f"python -c f=open('{path}','wb'); f.write(bytes({len(data)})); f.close()")
    # Keep each real shell command below the existing 256-byte argument budget.
    for start in range(0, len(data), 32):
        chunk = data[start:start + 32]
        if any(chunk):
            part = repr(chunk)
            command(guest, f"python -c f=open('{path}','r+b'); f.seek({start}); f.write({part}); f.close()")


def host_archive(name="safe", kind=tarfile.REGTYPE, payload=b"exact\0\xff"):
    stream = io.BytesIO()
    with tarfile.open(fileobj=stream, mode="w", format=tarfile.USTAR_FORMAT) as archive:
        info = tarfile.TarInfo(name)
        info.type = kind
        info.size = len(payload) if kind == tarfile.REGTYPE else 0
        archive.addfile(info, io.BytesIO(payload) if info.size else None)
    return stream.getvalue()[:2048] if kind == tarfile.REGTYPE else stream.getvalue()[:1536]


def host_tree(members):
    stream = io.BytesIO()
    with tarfile.open(fileobj=stream, mode="w", format=tarfile.USTAR_FORMAT) as archive:
        for name, directory, payload in members:
            info = tarfile.TarInfo(name)
            info.type = tarfile.DIRTYPE if directory else tarfile.REGTYPE
            info.size = 0 if directory else len(payload)
            archive.addfile(info, None if directory else io.BytesIO(payload))
    size = 1024 + sum(512 + (0 if directory else (len(payload) + 511) // 512 * 512)
                      for _, directory, payload in members)
    return stream.getvalue()[:size]


def expanded(guest):
    contains(guest.until("minik> ", timeout=BOOT_TIMEOUT), "/data mounted (v4")
    baseline = free_pages(guest.command("mem"))
    for path in ["/data/src", "/data/src/sub", "/data/src/empty"]:
        command(guest, "mkdir " + path)
    command(guest, "write /data/src/note alpha")
    command(guest, "python -c open('/data/src/sub/raw','wb').write(bytes(range(256))*3)")
    command(guest, "cp -r /data/src /data/copy")
    equal(guest, "/data/src/note", "/data/copy/note")
    equal(guest, "/data/src/sub/raw", "/data/copy/sub/raw")
    contains(guest.command("control stat /data/copy/empty"), "kind=1")
    contains(guest.command("cp -r /data/src /data/copy"), "already exists")
    for target, canonical in [
        ("/data/src/sub/new", "/data/src/sub/new"),
        ("/data/src/./new", "/data/src/new"),
        ("/data/src/sub/../new", "/data/src/new"),
        ("data/src/sub/../new", "/data/src/new"),
    ]:
        contains(guest.command("cp -r /data/src " + target), "invalid argument")
        contains(guest.command("control stat " + canonical), "not found")
    command(guest, "control chmod 000 /data/src/sub/raw")
    contains(guest.command("control run 1000 1000 0 /data/bin/cp -r /data/src /tmp/denied"),
             "permission denied")
    contains(guest.command("control stat /tmp/denied"), "not found")
    command(guest, "control chmod 644 /data/src/sub/raw")
    command(guest, "tar -cf /data/tree.tar /data/src")
    listing = guest.command("tar -tf /data/tree.tar")
    contains(listing, "src 0")
    contains(listing, "src/sub/raw 768")
    command(guest, "mkdir /data/out")
    command(guest, "tar -xf /data/tree.tar -C /data/out")
    equal(guest, "/data/src/sub/raw", "/data/out/src/sub/raw")
    equal(guest, "/data/src/note", "/data/out/src/note")
    contains(guest.command("control stat /data/out/src/empty"), "kind=1")
    contains(guest.command("tar -xf /data/tree.tar -C /data/out"), "already exists")
    # The original shell does not expand these glob metacharacters.
    assert guest.command("find /data/src -type f -name r* -size +700") == "/data/src/sub/raw\nminik> "
    assert guest.command("find /data/src -maxdepth 0") == "/data/src\nminik> "
    result = guest.command("find /data/src -type d -mindepth 1 -maxdepth 1")
    contains(result, "/data/src/sub\n")
    contains(result, "/data/src/empty\n")
    assert "/raw" not in result
    assert guest.command("find /data/src -type f -size 768 -name ???") == "/data/src/sub/raw\nminik> "
    assert guest.command("find /data/src -type f -size -1") == "minik> "
    contains(guest.command("find /data/src -type x"), "usage:")
    contains(guest.command("find /data/src -size +-1"), "usage:")
    contains(guest.command("find /data/src -maxdepth 17"), "usage:")
    command(guest, "control chmod 000 /data/src/sub")
    contains(guest.command("control run 1000 1000 0 /data/bin/find /data/src -name absent"),
             "permission denied")
    contains(guest.command("control run 1000 1000 0 /data/bin/tar -cf /tmp/denied.tar /data/src"),
             "permission denied")
    contains(guest.command("control stat /tmp/denied.tar"), "not found")
    command(guest, "control chmod 755 /data/src/sub")
    command(guest, "python -c open('/tmp/a','wb').write(b'one\\nsame\\nlast')")
    command(guest, "python -c open('/tmp/b','wb').write(b'two\\nsame\\nlast\\nextra\\n')")
    result = guest.command("diff -t /tmp/a /tmp/b")
    contains(result, "different: line 1\n< one\n> two\n")
    contains(result, "different: line 3\n< last\n\\ No newline at end of file\n> last\n")
    contains(result, "different: line 4\n> extra\n")
    contains(result, "sh: exit status 1")
    command(guest, "diff -t /tmp/a /tmp/a")
    command(guest, "touch /tmp/e")
    command(guest, "diff -t /tmp/e /tmp/e")
    contains(guest.command("diff -t /tmp/e /tmp/a"), "different: line 1\n> one")
    contains(guest.command("diff -t /tmp/a /tmp/e"), "different: line 1\n< one")
    contains(guest.command("diff -t /tmp/missing /tmp/a"), "sh: exit status 2")
    contains(guest.command("diff -t /data/src/sub/raw /tmp/a"), "invalid argument")
    command(guest, "python -c open('/data/line','wb').write(b'x'*4097)")
    contains(guest.command("diff -t /data/line /data/line"), "input too large")
    command(guest, "python -c open('/data/line','wb').write(b'x'*4095+b'\\n')")
    command(guest, "diff -t /data/line /data/line")
    command(guest, "rm /data/line")
    command(guest, "rm /tmp/a")
    command(guest, "rm /tmp/b")
    command(guest, "rm /tmp/e")
    command(guest, "mkdir /tmp/extract")
    good = [("tree/", True, b""), ("tree/sub/", True, b""),
            ("tree/sub/file", False, b"hello\n")]
    upload(guest, "/tmp/tree.tar", host_tree(good))
    command(guest, "tar -xf /tmp/tree.tar -C /tmp/extract")
    contains(guest.command("cat /tmp/extract/tree/sub/file"), "hello\n")
    command(guest, "rm /tmp/tree.tar")
    for members, message in [
        ([("fresh", False, b"x"), ("../escape", False, b"")], "invalid argument"),
        ([("fresh", False, b"x"), ("fresh", False, b"x")], "already exists"),
        ([("fresh", False, b"x"), ("fresh/child", False, b"")], "invalid argument"),
        ([("fresh/", True, b""), ("fresh/", True, b"")], "already exists"),
        ([("fresh/", True, b""), ("fresh/../escape", False, b"")], "invalid argument"),
    ]:
        upload(guest, "/tmp/bad.tar", host_tree(members))
        contains(guest.command("tar -xf /tmp/bad.tar -C /tmp/extract"), message)
        contains(guest.command("control stat /tmp/extract/fresh"), "not found")
        command(guest, "rm /tmp/bad.tar")
    # Type conflicts must not be treated as existing directories to merge.
    command(guest, "write /tmp/extract/collision keep")
    upload(guest, "/tmp/bad.tar", host_tree([("collision/", True, b"")]))
    contains(guest.command("tar -xf /tmp/bad.tar -C /tmp/extract"), "already exists")
    contains(guest.command("cat /tmp/extract/collision"), "keep")
    command(guest, "rm /tmp/bad.tar")
    command(guest, "rm /tmp/extract/collision")
    command(guest, "mkdir /tmp/piped")
    command(guest, "tar -cf - /data/src | tar -xf - -C /tmp/piped")
    equal(guest, "/data/src/sub/raw", "/tmp/piped/src/sub/raw")
    contains(guest.command("tar -cf - /data/src /data/src"), "already exists")
    command(guest, "write /tmp/keep preserved")
    contains(guest.command("tar -cf /tmp/keep /data/src"), "already exists")
    contains(guest.command("cat /tmp/keep"), "preserved")
    command(guest, "rm /tmp/keep")
    # Explicitly remove only known nodes; recursive deletion remains unavailable.
    for root in ["/tmp/extract/tree", "/tmp/piped/src"]:
        leaf = "file" if root.endswith("tree") else "raw"
        command(guest, f"rm {root}/sub/{leaf}")
        command(guest, f"rm -d {root}/sub")
        if root.endswith("src"):
            command(guest, f"rm {root}/note")
            command(guest, f"rm -d {root}/empty")
        command(guest, "rm -d " + root)
    command(guest, "rm -d /tmp/extract")
    command(guest, "rm -d /tmp/piped")
    contains(guest.command("probe filetools-expanded", timeout=600),
             "expanded tools closed-pipe/capacity/resources OK")
    assert free_pages(guest.command("mem")) == baseline
    contains(guest.command("disk flush"), "disk: flush complete")
    guest.halt()


def quoted(guest):
    contains(guest.until("minik> ", timeout=BOOT_TIMEOUT), "/data mounted (v4")
    baseline = free_pages(guest.command("mem"))
    command(guest, "python -c open('/tmp/space one','wb').write(b'hello\\n')")
    command(guest, "cp '/tmp/space one' '/tmp/space two'")
    command(guest, "diff '/tmp/space one' '/tmp/space two'")
    command(guest, "diff -t '/tmp/space one' '/tmp/space two'")
    contains(guest.command("hexdump '/tmp/space two'"), "68 65 6c 6c 6f 0a")
    assert guest.command("find '/tmp/space two' -name 'space *' -type f") == "/tmp/space two\nminik> "
    command(guest, "mv '/tmp/space two' '/tmp/space three'")
    command(guest, "rm '/tmp/space three'")
    command(guest, "mkdir /tmp/quoted")
    command(guest, "python -c open('/tmp/quoted/raw','wb').write(b'quoted\\n')")
    command(guest, "tar -cf '/tmp/space archive' /tmp/quoted")
    contains(guest.command("tar -tf '/tmp/space archive'"), "quoted/raw 7")
    command(guest, "cp -r /tmp/quoted '/tmp/space out'")
    command(guest, "tar -xf '/tmp/space archive' -C '/tmp/space out'")
    command(guest, "diff /tmp/quoted/raw '/tmp/space out/quoted/raw'")
    command(guest, "cp -r /tmp/quoted '/tmp/space copy'")
    command(guest, "diff /tmp/quoted/raw '/tmp/space copy/raw'")
    contains(guest.command("cp /tmp/quoted/raw /tmp/new ''"), "usage:")
    contains(guest.command("control stat /tmp/new"), "not found")
    contains(guest.command("hexdump ''"), "invalid argument")
    contains(guest.command("diff '' /tmp/quoted/raw"), "sh: exit status 2")
    assert guest.command("find /tmp/quoted -name ''") == "minik> "
    for root in ["/tmp/quoted", "/tmp/space out/quoted", "/tmp/space copy"]:
        command(guest, f"rm '{root}/raw'")
        command(guest, f"rm -d '{root}'")
    command(guest, "rm '/tmp/space out/raw'")
    command(guest, "rm -d '/tmp/space out'")
    command(guest, "rm '/tmp/space archive'")
    command(guest, "rm '/tmp/space one'")
    assert free_pages(guest.command("mem")) == baseline
    guest.halt()


def exercise(guest):
    contains(guest.until("minik> ", timeout=BOOT_TIMEOUT), "/data mounted (v4")
    baseline = free_pages(guest.command("mem"))
    for size in [0, 1, 511, 512, 513, 4096]:
        command(guest, f"python -c f=open('/tmp/src','wb'); f.write(bytes(range(256))*{size // 256}+bytes(range({size % 256}))); f.close()")
        command(guest, "cp /tmp/src /tmp/dst")
        equal(guest, "/tmp/src", "/tmp/dst")
        contains(guest.command("cp /tmp/src /tmp/src"), "already exists")
        contains(guest.command("cp /tmp/src /tmp/dst"), "already exists")
        command(guest, "rm /tmp/dst")
        command(guest, "rm /tmp/src")
    command(guest, "python -c f=open('/data/big','wb'); exec(\"for i in range(256):\\n f.write(bytes(range(256))*16)\"); f.close()")
    command(guest, "cp /data/big /data/copy")
    equal(guest, "/data/big", "/data/copy")
    contains(guest.command("cp /data/big /tmp/too-big"), "capacity exceeded")
    contains(guest.command("control stat /tmp/too-big"), "not found")
    command(guest, "mv /data/copy /data/moved")
    contains(guest.command("mv /data/moved /tmp/cross"), "cross-filesystem")
    equal(guest, "/data/big", "/data/moved")
    command(guest, "write /tmp/left first")
    command(guest, "write /tmp/right second")
    contains(guest.command("diff /tmp/left /tmp/right"), "different: byte 1 line 1")
    contains(guest.command("diff /tmp/missing /tmp/right"), "sh: exit status 2")
    command(guest, "cp /tmp/left /tmp/short")
    command(guest, "echo more >> /tmp/short")
    contains(guest.command("diff /tmp/left /tmp/short"), "different: EOF")
    command(guest, "mv /tmp/left /tmp/right")
    contains(guest.command("cat /tmp/right"), "first")
    command(guest, "mv /tmp/right /tmp/right")
    for root in ["/", "/data"]:
        contains(guest.command(f"rm -d {root}"), "(-42)")
    contains(guest.command("rm /tmp"), "directory requires -d")
    contains(guest.command("rm -d /tmp"), "not empty")
    command(guest, "mkdir /tmp/tree")
    command(guest, "mkdir /tmp/tree/sub")
    command(guest, "write /tmp/tree/sub/note found")
    contains(guest.command("find /tmp/tree"), "/tmp/tree/sub/note")
    command(guest, "cp tmp/tree/sub/note tmp/tree/local")
    equal(guest, "/tmp/tree/sub/note", "/tmp/tree/local")
    contains(guest.command("find tmp/tree"), "tmp/tree/sub/note")
    command(guest, "mv tmp/tree/local tmp/tree/renamed")
    command(guest, "rm tmp/tree/renamed")
    contains(guest.command("echo abc | hexdump"), "00000000: 61 62 63 0a\n00000004")
    command(guest, "touch /tmp/empty")
    assert guest.command("hexdump /tmp/empty") == "00000000\nminik> "
    command(guest, "python -c open('/tmp/raw','wb').write(bytes(range(17)))")
    command(guest, "cp /tmp/raw /data/ram-copy")
    equal(guest, "/tmp/raw", "/data/ram-copy")
    command(guest, "rm /data/ram-copy")
    command(guest, "hexdump < /tmp/raw > /tmp/hex")
    contains(guest.command("cat /tmp/hex"), "00000010: 10\n00000011")
    command(guest, "mkdir /data/extracted")
    command(guest, "tar -cf /data/big.tar /data/big /tmp/empty /tmp/raw")
    contains(guest.command("tar -tf /data/big.tar"), "big 1048576\nempty 0\nraw 17")
    command(guest, "tar -xf /data/big.tar -C /data/extracted")
    equal(guest, "/data/big", "/data/extracted/big")
    equal(guest, "/tmp/raw", "/data/extracted/raw")
    command(guest, "diff /tmp/empty /data/extracted/empty")
    contains(guest.command("tar -xf /data/big.tar -C /data/extracted"), "already exists")
    command(guest, "tar -cf /tmp/zero.tar")
    command(guest, "tar -tf /tmp/zero.tar")
    contains(guest.command("tar -cf /tmp/dup.tar /tmp/raw /tmp/raw"), "already exists")
    command(guest, "tar -cf /tmp/dir.tar /tmp/tree")
    contains(guest.command("tar -tf /tmp/dir.tar"), "tree/sub/note")
    command(guest, "rm /tmp/dir.tar")
    command(guest, "mkdir /tmp/pipe")
    command(guest, "tar -cf - /tmp/raw | tar -xf - -C /tmp/pipe")
    equal(guest, "/tmp/raw", "/tmp/pipe/raw")
    contains(guest.command("tar -cf - /tmp/raw | tar -tf -"), "raw 17")
    # Stream all generated archive bytes back as hex and check host compatibility.
    command(guest, "tar -cf /tmp/native.tar /tmp/raw")
    output = guest.command("hexdump /tmp/native.tar")
    data = bytes(int(value, 16) for line in output.splitlines() if ": " in line
                 for value in line.split(": ", 1)[1].split())
    with tarfile.open(fileobj=io.BytesIO(data), mode="r:") as archive:
        assert archive.getnames() == ["raw"]
        assert archive.extractfile("raw").read() == bytes(range(17))
    command(guest, "rm /tmp/native.tar")
    upload(guest, "/tmp/host.tar", host_archive())
    contains(guest.command("tar -tf /tmp/host.tar"), "safe 7")
    command(guest, "tar -xf /tmp/host.tar -C /tmp/pipe")
    contains(python(guest, "print(open('/tmp/pipe/safe','rb').read()==b'exact\\0\\xff')"), "True\n")
    command(guest, "rm /tmp/host.tar")
    for name, kind in [("../escape", tarfile.REGTYPE), ("/absolute", tarfile.REGTYPE),
                       ("nested/file", tarfile.REGTYPE), ("link", tarfile.SYMTYPE),
                       ("device", tarfile.CHRTYPE)]:
        upload(guest, "/tmp/bad.tar", host_archive(name, kind))
        contains(guest.command("tar -xf /tmp/bad.tar -C /tmp/pipe"), "invalid argument")
        command(guest, "rm /tmp/bad.tar")
    upload(guest, "/tmp/bad.tar", b"broken" + bytes(1018))
    contains(guest.command("tar -tf /tmp/bad.tar"), "invalid argument")
    command(guest, "rm /tmp/bad.tar")
    upload(guest, "/tmp/bad.tar", host_archive()[:520])
    contains(guest.command("tar -tf /tmp/bad.tar"), "invalid argument")
    command(guest, "rm /tmp/bad.tar")
    contains(guest.command("tar -cf /tmp/over.tar /data/big"), "input too large")
    contains(guest.command("control stat /tmp/over.tar"), "not found")
    contains(guest.command("rm -r /tmp/tree"), "no recursion")
    contains(guest.command("cp /tmp/missing /tmp/new"), "not found")
    command(guest, "control chmod 000 /tmp/right")
    contains(guest.command("control run 1000 1000 0 /data/bin/cp /tmp/right /tmp/denied"), "permission denied")
    command(guest, "control chmod 700 /data/extracted")
    contains(guest.command("control run 1000 1000 0 /data/bin/find /data/extracted"), "permission denied")
    command(guest, "control chmod 644 /tmp/right")
    # Open descriptions remain valid through native mv replacement and rm.
    contains(guest.command("probe filetools", timeout=600), "native tools open-FD/capacity/resources OK")
    # Empty directories can be explicitly removed; referenced/nonempty cannot.
    command(guest, "rm /tmp/tree/sub/note")
    command(guest, "rm -d /tmp/tree/sub")
    command(guest, "rm -d /tmp/tree")
    for _ in range(6):
        command(guest, "cp /tmp/raw /tmp/cycle")
        command(guest, "mv /tmp/cycle /tmp/cycle2")
        command(guest, "rm /tmp/cycle2")
        command(guest, "diff /tmp/raw /tmp/raw")
    assert free_pages(guest.command("mem")) == baseline
    contains(guest.command("disk flush"), "disk: flush complete")
    guest.halt()


def limits(guest):
    contains(guest.until("minik> ", timeout=BOOT_TIMEOUT), "/data mounted (v4")
    path = "/data"
    directories = []
    for _ in range(18):
        path += "/x"
        command(guest, "mkdir " + path)
        directories.append(path)
    contains(guest.command("find /data/x"), "depth limit 16")
    contains(guest.command("cp -r /data/x /tmp/deep"), "input too large")
    contains(guest.command("control stat /tmp/deep"), "not found")
    contains(guest.command("tar -cf /tmp/deep.tar /data/x"), "input too large")
    contains(guest.command("control stat /tmp/deep.tar"), "not found")
    for path in reversed(directories):
        command(guest, "rm -d " + path)
    # Canonical paths fit, but the caller's spelling may overflow the traversal buffer.
    start = "./" * 60 + "tmp"
    command(guest, "touch /tmp/long-child")
    contains(guest.command("find " + start), "input too large")
    contains(guest.command("cp -r " + start + " /data/longcopy"), "input too large")
    contains(guest.command("control stat /data/longcopy"), "not found")
    contains(guest.command("tar -cf /data/long.tar " + start), "input too large")
    contains(guest.command("control stat /data/long.tar"), "not found")
    command(guest, "rm /tmp/long-child")
    command(guest, "mkdir /data/limited")
    command(guest, "mkdir /data/limited/sub")
    command(guest, "write /data/limited/sub/note bounded")
    command(guest, "tar -cf /data/limited.tar /data/limited")
    created = []
    for i in range(64):
        path = f"/tmp/full{i}"
        output = guest.command("touch " + path)
        if "capacity exhausted" in output:
            break
        assert output == "minik> ", output
        created.append(path)
    else:
        raise AssertionError("RAMFS 64-node limit not reached")
    contains(guest.command("cp /etc/motd /tmp/overflow"), "capacity exhausted")
    contains(guest.command("cp -r /etc/motd /tmp/overflow"), "capacity exhausted")
    contains(guest.command("tar -cf /tmp/overflow /etc/motd"), "capacity exhausted")
    for path in created[-2:]:
        command(guest, "rm " + path)
    created = created[:-2]
    contains(guest.command("cp -r /data/limited /tmp/partial"), "capacity exhausted")
    contains(guest.command("control stat /tmp/partial/sub/note"), "not found")
    command(guest, "rm -d /tmp/partial/sub")
    command(guest, "rm -d /tmp/partial")
    contains(guest.command("tar -xf /data/limited.tar -C /tmp"), "capacity exhausted")
    contains(guest.command("control stat /tmp/limited/sub/note"), "not found")
    command(guest, "rm -d /tmp/limited/sub")
    command(guest, "rm -d /tmp/limited")
    for path in created:
        command(guest, "rm " + path)
    guest.halt()


def main():
    with tempfile.TemporaryDirectory(prefix="filetools-", dir=ROOT / "build") as directory:
        blank = Path(directory) / "blank.img"
        provision(blank, version=4)
        initial = Minik(network=False, disk=blank)
        try:
            contains(initial.until("minik> ", timeout=BOOT_TIMEOUT), "/data mounted (v4")
            initial.halt()
        finally:
            initial.close()
        disk = Path(directory) / "private.img"
        upgrade(blank, disk, version=4,
                additions=[f"/data/bin/{name}={USER_ELFS / name}" for name in TOOLS])
        guest = FileGuest(network=False, disk=disk)
        try:
            exercise(guest)
        except Exception:
            sys.stderr.write(guest.transcript.decode(errors="replace"))
            raise
        finally:
            guest.close()
        quoted_disk = Path(directory) / "quoted.img"
        upgrade(blank, quoted_disk, version=4,
                additions=[f"/data/bin/{name}={USER_ELFS / name}" for name in TOOLS])
        guest = FileGuest(network=False, disk=quoted_disk)
        try:
            quoted(guest)
        except Exception:
            sys.stderr.write(guest.transcript.decode(errors="replace"))
            raise
        finally:
            guest.close()
        expanded_disk = Path(directory) / "expanded.img"
        upgrade(blank, expanded_disk, version=4,
                additions=[f"/data/bin/{name}={USER_ELFS / name}" for name in TOOLS])
        guest = FileGuest(network=False, disk=expanded_disk)
        try:
            expanded(guest)
        except Exception:
            sys.stderr.write(guest.transcript.decode(errors="replace"))
            raise
        finally:
            guest.close()
        guest = FileGuest(network=False, disk=expanded_disk, disk_options=",readonly=on")
        try:
            contains(guest.until("minik> ", timeout=BOOT_TIMEOUT), "/data mounted (v4")
            equal(guest, "/data/src/sub/raw", "/data/copy/sub/raw")
            equal(guest, "/data/src/sub/raw", "/data/out/src/sub/raw")
            contains(guest.command("cp -r /data/src /data/new"), "read-only")
            contains(guest.command("tar -cf /data/new.tar /data/src"), "read-only")
            contains(guest.command("tar -xf /data/tree.tar -C /data/copy"), "read-only")
            guest.halt()
        finally:
            guest.close()
        limit_disk = Path(directory) / "limits.img"
        upgrade(blank, limit_disk, version=4,
                additions=[f"/data/bin/{name}={USER_ELFS / name}" for name in TOOLS])
        guest = FileGuest(network=False, disk=limit_disk)
        try:
            limits(guest)
        except Exception:
            sys.stderr.write(guest.transcript.decode(errors="replace"))
            raise
        finally:
            guest.close()
        validate(disk.read_bytes())
        guest = FileGuest(network=False, disk=disk)
        try:
            contains(guest.until("minik> ", timeout=BOOT_TIMEOUT), "/data mounted (v4")
            equal(guest, "/data/big", "/data/extracted/big")
            equal(guest, "/data/big", "/data/moved")
            contains(guest.command("tar -tf /data/big.tar"), "big 1048576")
            contains(guest.command("control stat /data/copy"), "not found")
            guest.halt()
        finally:
            guest.close()
    print("File tools: recursive copies, directory archives, text/filters, typed argv, original capacities, permissions/pipes/open FDs/resources and v4 reboots OK")


if __name__ == "__main__":
    main()
