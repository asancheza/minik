#!/usr/bin/env python3
"""Portable upstream/native-libc tests, not guest/kernel/ABI evidence."""
import gzip
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import shlex
import struct
import subprocess
import tempfile
import zipfile
import zlib

ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT / "build/ports-compression"
HOST = OUT / "host"
HOST.mkdir(parents=True, exist_ok=True)
CC = os.environ.get("HOST_CC", "x86_64-linux-gnu-gcc")
OBJCOPY = os.environ.get("HOST_OBJCOPY", "x86_64-linux-gnu-objcopy")
RUNNER = shlex.split(os.environ.get("COMPRESSION_RUNNER", "qemu-x86_64 -L /usr/x86_64-linux-gnu"))


def run(args, **kwargs):
    return subprocess.run(args, check=True, cwd=ROOT, **kwargs)


runtime = [ROOT / f"build/c/{name}.o" for name in
           ("memory", "strings", "ctype", "stdio", "format", "convert",
            "environment", "time", "paths", "getopt", "math", "locale")]
runtime += sorted((ROOT / "build/c/musl-math").glob("*.o"))
symbols = {"errno", "open", "close", "read", "write", "lseek", "perror",
           "stat", "getcwd", "dup2", "unlink", "mkdir", "exit", "abort"}
for obj in runtime:
    text = run(["x86_64-linux-gnu-nm", "-g", "--defined-only", str(obj)],
               capture_output=True, text=True).stdout
    symbols.update(line.split()[-1] for line in text.splitlines() if line.split())
mapping = HOST / "symbols"
mapping.write_text("".join(f"{s} test_{s}\n" for s in sorted(symbols)) +
                   "__wrap_read __wrap_test_read\n__real_read __real_test_read\n"
                   "__wrap_write __wrap_test_write\n__real_write __real_test_write\n")


def renamed(source):
    target = HOST / source.name
    run([OBJCOPY, "--redefine-syms", str(mapping), str(source), str(target)])
    return str(target)


runtime = [renamed(obj) for obj in runtime]
run([CC, "-std=c11", "-O2", "-c", "user/compression/host.c", "-o", str(HOST / "shim.o")])
common = sorted(p for p in (OUT / "obj").glob("*.o")
                if p.name not in ("gzip-adapter.o", "unzip-adapter.o", "bounds.o")
                and not p.name.startswith("minizip-"))
for name in ("gzip", "unzip"):
    objects = [OUT / "obj" / f"{name}-adapter.o", *common]
    if name == "gzip":
        objects.append(OUT / "obj/bounds.o")
    else:
        objects += [OUT / "obj/minizip-unzip.o", OUT / "obj/minizip-ioapi.o"]
    flags = ["-Wl,--wrap=test_read,--wrap=test_write"] if name == "gzip" else []
    run([CC, "-no-pie", "-Wl,--gc-sections", *flags, *map(renamed, objects),
         *runtime, str(HOST / "shim.o"), "-o", str(HOST / name)])
(HOST / "gunzip").write_bytes((HOST / "gzip").read_bytes())
(HOST / "gunzip").chmod(0o755)
count = 0


def check(name, args=(), data=b"", expected=None, fail=False, cwd=None, env=None):
    global count
    result = subprocess.run([*RUNNER, str(HOST / name), *map(str, args)],
                            input=data, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                            cwd=cwd or ROOT, timeout=60, env={**os.environ, **(env or {})})
    if (result.returncode == 0) == fail or (expected is not None and result.stdout != expected):
        raise AssertionError((name, args, result.returncode, result.stderr, result.stdout[:100]))
    count += 1
    return result


with tempfile.TemporaryDirectory(prefix="cases-", dir=HOST) as temp:
    directory = Path(temp)
    payload = b"native compression\n" * 1000 + bytes(range(256))
    compressed = check("gzip", data=payload).stdout
    assert gzip.decompress(compressed) == payload
    check("gunzip", data=compressed, expected=payload)
    check("gzip", ["-dc"], data=compressed, expected=payload)
    check("gunzip", data=compressed + compressed, expected=payload * 2)
    check("gunzip", data=b"", fail=True)
    check("gunzip", data=b"plain input", fail=True)
    check("gunzip", data=compressed[:-3], fail=True)
    check("gunzip", data=compressed + compressed[:-1], fail=True)
    corrupt = bytearray(compressed)
    corrupt[-8] ^= 1
    check("gunzip", data=bytes(corrupt), fail=True)
    check("gzip", ["--unsupported"], fail=True)
    check("gzip", ["-t"], data=compressed, expected=b"")
    check("gzip", ["-t"], data=bytes(corrupt), fail=True)
    check("gunzip", data=gzip.compress(b"x" * 2097153), fail=True)
    check("gzip", data=b"x" * 2097153, fail=True)
    check("gzip", data=os.urandom(2097152), fail=True)
    check("gunzip", data=gzip.compress(b"x" * 2097152), expected=b"x" * 2097152)
    for i in range(2):
        source = directory / f"file{i}"
        source.write_bytes(payload)
        check("gzip", ["-k", source])
        assert source.read_bytes() == payload
        assert gzip.decompress(Path(str(source) + ".gz").read_bytes()) == payload
    check("gunzip", ["-c", directory / "file0.gz", directory / "file1.gz"], expected=payload * 2)
    check("gzip", [directory / "file0"], fail=True)
    assert (directory / "file0").read_bytes() == payload
    check("gunzip", [directory / "file0.gz"], fail=True)
    check("gunzip", ["-f", directory / "file0.gz"])
    assert not (directory / "file0.gz").exists()
    assert (directory / "file0").read_bytes() == payload
    source = directory / "delete"
    source.write_bytes(payload)
    check("gzip", [source])
    assert not source.exists()
    archive = directory / "delete.gz"
    check("gunzip", [archive])
    assert not archive.exists() and source.read_bytes() == payload
    archive.write_bytes(bytes(corrupt))
    source.unlink()
    check("gunzip", [archive], fail=True)
    assert archive.exists() and not source.exists()
    for injected in ("READ", "WRITE", "CLOSE"):
        source.write_bytes(payload)
        archive.unlink()
        check("gzip", [source], fail=True, env={f"COMPRESSION_FAIL_{injected}": "1"})
        assert source.read_bytes() == payload and not archive.exists()
        source.unlink()
        archive.write_bytes(compressed)
        check("gunzip", [archive], fail=True, env={f"COMPRESSION_FAIL_{injected}": "1"})
        assert archive.exists() and not source.exists()
    # The host shim's write loop is deliberately limited to five bytes.
    check("gzip", data=payload, expected=compressed)

    def make_zip(name, entries, method=zipfile.ZIP_DEFLATED):
        path = directory / name
        with zipfile.ZipFile(path, "w", compression=method) as z:
            for entry, contents in entries:
                z.writestr(entry, contents)
        return path

    archive = make_zip("valid.zip", [("nested/", b""), ("nested/data", payload), ("empty", b"")])
    check("unzip", ["-l", archive])
    check("unzip", ["-t", archive], expected=b"")
    check("unzip", ["-d", "output", archive], cwd=directory)
    assert (directory / "output/nested/data").read_bytes() == payload
    assert (directory / "output/empty").read_bytes() == b""
    check("unzip", ["-d", "output", archive], cwd=directory, fail=True)
    check("unzip", ["-o", "-d", "output", archive], cwd=directory)
    archive = directory / "zip64.zip"
    with zipfile.ZipFile(archive, "w", compression=zipfile.ZIP_DEFLATED) as z:
        with z.open("zip64", "w", force_zip64=True) as entry:
            entry.write(payload)
    check("unzip", ["-t", archive], expected=b"")
    check("unzip", [archive], cwd=directory)
    assert (directory / "zip64").read_bytes() == payload
    for entry in ("../escape", "/escape", "nested/../../escape", "a\\..\\escape",
                  "C:escape", "a//escape", "." * 48, "x" * 128, "./escape"):
        archive = make_zip("unsafe.zip", [(entry, b"bad")])
        check("unzip", [archive], cwd=directory, fail=True)
    link = zipfile.ZipInfo("link")
    link.create_system = 3
    link.external_attr = 0o120777 << 16
    archive = make_zip("link.zip", [(link, b"target")])
    check("unzip", [archive], cwd=directory, fail=True)
    archive = make_zip("large.zip", [("large", b"x" * 2097153)])
    check("unzip", [archive], cwd=directory, fail=True)
    archive = make_zip("total.zip", [("one", b"x" * 1048577), ("two", b"x" * 1048576)])
    check("unzip", ["-t", archive], fail=True)
    archive = make_zip("many.zip", [(str(i), b"") for i in range(33)])
    check("unzip", ["-l", archive], fail=True)
    archive = make_zip("long-list.zip", [("x" * 300, b"")])
    check("unzip", ["-l", archive], fail=True)
    # Preserve valid ZIP structure/CRC/sizes while damaging only deflate framing.
    def framed_zip(contents, damage):
        codec = zlib.compressobj(wbits=-15)
        stream = damage(codec.compress(contents) + codec.flush())
        name = b"framing"
        crc = zlib.crc32(contents)
        local = struct.pack("<IHHHHHIIIHH", 0x04034b50, 20, 0, 8, 0, 0,
                            crc, len(stream), len(contents), len(name), 0) + name + stream
        central = struct.pack("<IHHHHHHIIIHHHHHII", 0x02014b50, 20, 20, 0, 8, 0, 0,
                              crc, len(stream), len(contents), len(name), 0, 0, 0, 0, 0, 0) + name
        end = struct.pack("<IHHHHIIH", 0x06054b50, 0, 0, 1, 1, len(central), len(local), 0)
        path = directory / "framing.zip"
        path.write_bytes(local + central + end)
        return path
    for contents in (b"", b"a" * 4096):
        check("unzip", ["-t", framed_zip(contents, lambda stream: stream)])
        check("unzip", ["-t", framed_zip(contents, lambda stream: stream[:-1])], fail=True)
        check("unzip", ["-t", framed_zip(contents, lambda stream: stream + b"junk")], fail=True)
    archive = make_zip("stored.zip", [("stored", payload)], zipfile.ZIP_STORED)
    check("unzip", [archive], cwd=directory)
    assert (directory / "stored").read_bytes() == payload
    for injected in ("READ", "WRITE", "CLOSE"):
        (directory / "stored").unlink(missing_ok=True)
        check("unzip", [archive], cwd=directory, fail=True,
              env={f"COMPRESSION_FAIL_{injected}": "1"})
        assert not (directory / "stored").exists()
    raw = bytearray(archive.read_bytes())
    name_length, extra_length = struct.unpack_from("<HH", raw, 26)
    raw[30 + name_length + extra_length] ^= 1
    archive.write_bytes(raw)
    check("unzip", ["-t", archive], fail=True)
    archive.write_bytes(raw[:-25])
    check("unzip", [archive], cwd=directory, fail=True)
    check("unzip", ["-p", "unsupported", archive], fail=True)
    assert not (directory / "escape").exists()

spec = importlib.util.spec_from_file_location("stage_user", ROOT / "tools/stage_user.py")
stage = importlib.util.module_from_spec(spec)
spec.loader.exec_module(stage)
report = {"portable_cases": count, "guest_validation": "not run",
          "host_shim": "native libc objects; 7-byte reads, 5-byte writes; injected I/O/close errors",
          "source": json.loads((ROOT / "user/compression/manifest.json").read_text()),
          "binaries": {}}
for name in ("gzip", "gunzip", "unzip"):
    binary = OUT / name
    original = OUT / ("gzip.debug" if name == "gunzip" else name + ".debug")
    stage.verify(original.read_bytes(), binary.read_bytes())
    _, segments = stage.load_image(binary.read_bytes())
    pages = set()
    for address, _, _, size, _, _, _ in segments:
        pages.update(range(address // 4096, (address + size + 4095) // 4096))
    assert len(pages) < 512 and binary.stat().st_size < 2097152
    report["binaries"][name] = {
        "sha256": hashlib.sha256(binary.read_bytes()).hexdigest(),
        "stripped_bytes": binary.stat().st_size, "loaded_pages": len(pages),
        "loaded_bytes": len(pages) * 4096}
    print(f"{name}: static ELF verified, {binary.stat().st_size} disk bytes, {len(pages)} loaded pages")
frames = [int(line.split("\t")[1]) for path in (OUT / "obj").glob("*.su")
          for line in path.read_text().splitlines()]
assert frames and max(frames) < 32768
report["maximum_compiler_frame_bytes"] = max(frames)
(OUT / "report.json").write_text(json.dumps(report, indent=2) + "\n")
print(f"Compression portable tests: {count} PASS; native-libc 7-byte reads/5-byte writes; no guest evidence")
