#!/usr/bin/env python3
"""Verify locally supplied, unchanged macOS executables; never download Apple code."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import runpy
import shlex
import shutil
import struct
import subprocess
import sys
import tempfile


ROOT = Path(__file__).resolve().parents[1]


def commands(content):
    offset = 32
    for _ in range(struct.unpack_from("<I", content, 16)[0]):
        command, size = struct.unpack_from("<II", content, offset)
        yield command, offset
        offset += size


def mutations(echo):
    entries = dict(commands(echo))
    data_segment = next(
        offset for command, offset in commands(echo)
        if command == 0x19 and echo[offset + 8:offset + 24].rstrip(b"\0") == b"__DATA_CONST"
    )
    data_offset = struct.unpack_from("<Q", echo, data_segment + 40)[0]
    fixups = struct.unpack_from("<I", echo, entries[0x80000034] + 8)[0]
    starts, imports, symbols, count = struct.unpack_from("<IIII", echo, fixups + 4)
    starts += fixups
    imports += fixups
    symbols += fixups
    segment_record = starts + struct.unpack_from("<I", echo, starts + 12)[0]
    result = {}

    def changed(label, offset, fmt, value):
        content = bytearray(echo)
        struct.pack_into(fmt, content, offset, value)
        result[label] = content

    changed("bad-main", entries[0x80000028] + 8, "<Q", data_offset)
    changed("bad-command", entries[0x1B], "<I", 0xDEADBEEF)
    changed("bad-import-count", fixups + 16, "<I", 65)
    changed("bad-import-ordinal", imports, "<I",
            struct.unpack_from("<I", echo, imports)[0] + 1)
    changed("bad-import-weak", imports, "<I",
            struct.unpack_from("<I", echo, imports)[0] | 256)
    result["bad-import-weak"] = result["bad-import-weak"].replace(
        b"___mb_cur_max\0", b"___absent_max\0")
    changed("bad-bind-ordinal", data_offset, "<Q",
            (struct.unpack_from("<Q", echo, data_offset)[0] & ~0xFFFFFF) | count)
    changed("bad-bind-addend", data_offset, "<Q",
            struct.unpack_from("<Q", echo, data_offset)[0] | (1 << 24))
    changed("bad-chain-overlap", data_offset, "<Q",
            (struct.unpack_from("<Q", echo, data_offset)[0] & ~(4095 << 51)) | (1 << 51))
    changed("bad-chain-page", segment_record + 22, "<H", 4095)
    changed("bad-chain-format", segment_record + 6, "<H", 1)
    changed("bad-chain-record", starts + 12, "<I", 0x10000)
    changed("bad-fixup-size", entries[0x80000034] + 12, "<I", 27)
    text_segment = next(offset for command, offset in commands(echo)
                        if command == 0x19 and echo[offset + 8:offset + 24].rstrip(b"\0") == b"__TEXT")
    changed("bad-initializer", text_segment + 72 + 64, "<I", 9)
    result["bad-library"] = echo.replace(b"/usr/lib/libSystem.B.dylib",
                                        b"/usr/lib/libBogusX.B.dylib")
    result["bad-symbol"] = echo.replace(b"_getenv\0", b"_absent\0")
    valid = {}
    for pointer_format in (2, 6):
        content = bytearray(echo)
        struct.pack_into("<H", content, segment_record + 6, pointer_format)
        target = 0x1100 + (0x100000000 if pointer_format == 2 else 0)
        next_bits = struct.unpack_from("<Q", content, data_offset)[0] & (4095 << 51)
        struct.pack_into("<Q", content, data_offset, target | next_bits)
        struct.pack_into("<I", content, data_offset + 0x100, 1)
        valid[f"synthetic-rebase-{pointer_format}"] = content
    return result, valid


def guest(fixtures, prepare):
    sys.path.insert(0, str(ROOT / "tools"))
    import storage
    from darwin import existing
    from smoke import contains, free_pages

    fixtures = Path(fixtures)
    cpus = os.environ.get("CPUS", "2")
    storage.LOG = ROOT / f"build/darwin-originals-{cpus}.log"
    storage.LOG.write_bytes(b"")
    os.environ["MINIK_TEST_ISO"] = "build/darwin/minik.iso"
    provision = runpy.run_path(str(ROOT / "tools/disk-image.py"))["provision"]
    upgrade = runpy.run_path(str(ROOT / "tools/upgrade-image.py"))["upgrade"]
    subprocess.run(["make", "-s", "c-program", "C_SOURCE=user/examples/darwin-io.c",
                    "C_OUTPUT=build/darwin/darwin-io"], cwd=ROOT, check=True,
                   stdout=subprocess.DEVNULL)
    expected = json.loads((fixtures / "expected.json").read_text())
    programs = {path.name: path for path in fixtures.glob("mac-*")}
    target = ROOT / "build/darwin/macos-data.img"
    retained = prepare and os.path.lexists(target)
    if retained:
        for forbidden in (ROOT / "build/minik-data.img", ROOT / "build/darwin/minik-data.img"):
            if forbidden.exists() and target.samefile(forbidden):
                raise ValueError(f"{target}: aliases a protected Minik disk")
        existing(target, programs)
    with tempfile.TemporaryDirectory(prefix="darwin-originals-", dir=ROOT / "build") as directory:
        directory = Path(directory)
        blank, disk = directory / "blank.img", directory / "apps.img"
        provision(blank)
        with storage.boot(blank) as (vm, _):
            vm.halt()
        additions = [f"/data/{path.name}={path}" for path in fixtures.iterdir()
                     if path.name != "expected.json"]
        additions.append(f"/data/darwin-io={ROOT / 'build/darwin/darwin-io'}")
        upgrade(blank, disk, additions=additions)
        with storage.boot(disk) as (vm, _):
            baseline = free_pages(vm.command("mem"))
            for name in ("mac-true", "mac-true-x64"):
                assert vm.command(f"/data/{name}") == "minik> "
            for name in ("mac-false", "mac-false-x64"):
                vm.command(f"write /tmp/darwin-status /data/{name}")
                contains(vm.command("source /tmp/darwin-status"), "exit status 1")
            posix = False
            for case in expected:
                for name in ("mac-echo", "mac-echo-x64"):
                    command = f"/data/{name} " + " ".join(map(shlex.quote, case["args"]))
                    if case["posix"] != posix:
                        control = ("export POSIXLY_CORRECT=1" if case["posix"]
                                   else "unset POSIXLY_CORRECT")
                        assert vm.command(control) == "minik> "
                        posix = case["posix"]
                    output = vm.command(command)
                    assert output == case["output"] + "minik> ", (case, output)
            if posix:
                assert vm.command("unset POSIXLY_CORRECT") == "minik> "
            for name in ("synthetic-rebase-2", "synthetic-rebase-6"):
                assert vm.command(f"/data/{name} rebase-ok") == "rebase-ok\nminik> "
            for path in sorted(fixtures.glob("bad-*")):
                contains(vm.command(f"/data/{path.name}"), "invalid argument")
            for path in sorted(fixtures.glob("reject-*")):
                contains(vm.command(f"/data/{path.name}"), "invalid argument")
            contains(vm.command("/data/mac-echo pipe-ok | cat"), "pipe-ok\n")
            output = vm.command("/data/darwin-io")
            contains(output, "mac-echo: fflush: Broken pipe\n")
            contains(output, "Darwin original: broken pipe propagated\n")
            assert vm.command("/data/mac-echo after-error") == "after-error\nminik> "
            # Reuse a tested fixture: the private filesystem has only 32 nodes.
            assert vm.command("/data/mac-echo disk-ok > /data/bad-symbol") == "minik> "
            contains(vm.command("cat /data/bad-symbol"), "disk-ok\n")
            assert free_pages(vm.command("mem")) == baseline, "Darwin load/failure leaked frames"
            contains(vm.command("/bin/echo native-still-works"), "native-still-works\n")
            vm.halt()
        with storage.boot(disk) as (vm, _):
            contains(vm.command("cat /data/bad-symbol"), "disk-ok\n")
            assert vm.command("/data/mac-echo reboot-ok") == "reboot-ok\nminik> "
            vm.halt()
        if prepare:
            if retained:
                print(f"Preserving {target}")
            else:
                ready = directory / "ready.img"
                upgrade(blank, ready, additions=[f"/data/{name}={path}"
                                                for name, path in programs.items()])
                with storage.boot(ready) as (vm, _):
                    assert vm.command("/data/mac-echo ready") == "ready\nminik> "
                    vm.halt()
                os.link(ready, target)
                print(f"Prepared {target}: /data/mac-echo, /data/mac-true, /data/mac-false")
    print("Darwin originals: unchanged universal/thin true/false/echo, imports, argv/env, "
          "synthetic rebases, explicit rejection, pipes, persistence and reclamation passed")


def host(prepare):
    if sys.platform != "darwin":
        raise SystemExit("Run this on macOS; original Apple binaries are local fixtures only.")
    cases = [
        ([], False), (["hello", "from", "macOS"], False), (["-n", "no-newline"], False),
        (["", "two words", "last"], False), ([r"line\nnext"], False),
        ([r"before\cafter"], False), (["-n", "POSIX"], True),
        ([r"one\ttwo", r"\0101"], True), (["--", "literal"], False),
    ]
    with tempfile.TemporaryDirectory(prefix="darwin-originals-") as directory:
        fixtures = Path(directory)
        hashes = {}
        for name, source in (("true", "/usr/bin/true"), ("false", "/usr/bin/false"),
                             ("echo", "/bin/echo")):
            target = fixtures / f"mac-{name}"
            shutil.copyfile(source, target)
            hashes[name] = hashlib.sha256(target.read_bytes()).hexdigest()
            assert hashes[name] == hashlib.sha256(Path(source).read_bytes()).hexdigest()
            subprocess.run(["xcrun", "lipo", source, "-thin", "x86_64", "-output",
                            str(fixtures / f"mac-{name}-x64")], check=True)
        for source in ("/bin/ls", "/usr/bin/wc"):
            shutil.copyfile(source, fixtures / f"reject-{Path(source).name}")
        expected = []
        for args, posix in cases:
            env = dict(os.environ, LC_ALL="C")
            env.pop("POSIXLY_CORRECT", None)
            env.pop("POSIX_PEDANTIC", None)
            if posix:
                env["POSIXLY_CORRECT"] = "1"
            output = subprocess.run(["/bin/echo", *args], env=env, check=True,
                                    capture_output=True, text=True).stdout
            expected.append({"args": args, "posix": posix, "output": output})
        malformed, valid = mutations((fixtures / "mac-echo-x64").read_bytes())
        universal = (fixtures / "mac-echo").read_bytes()
        for label, offset, value in (("count", 4, 17), ("offset", 16, 0xFFFFFF00),
                                     ("alignment", 24, 31), ("arm-only", 8, 0x0100000C)):
            content = bytearray(universal)
            struct.pack_into(">I", content, offset, value)
            malformed[f"bad-fat-{label}"] = content
        overlap = bytearray(universal)
        overlap[28:48] = overlap[8:28]
        malformed["bad-fat-overlap"] = overlap
        for name, content in {**malformed, **valid}.items():
            (fixtures / name).write_bytes(content)
        (fixtures / "expected.json").write_text(json.dumps(expected))
        subprocess.run(["docker", "run", "--rm", "--network", "none",
                        "-e", f"CPUS={os.environ.get('CPUS', '2')}",
                        "-e", "PYTHONDONTWRITEBYTECODE=1",
                        "-v", f"{ROOT}:/work", "-v", f"{fixtures}:/fixtures:ro",
                        os.environ.get("IMAGE", "minik-dev"),
                        "python3", "/work/tools/darwin-originals.py", "--guest", "/fixtures",
                        *(["--prepare"] if prepare else [])], check=True)
        (ROOT / f"build/darwin-originals-{os.environ.get('CPUS', '2')}.json").write_text(json.dumps(
            {"unchanged_host_sha256": hashes, "echo_cases": expected,
             "rejected_mutations": sorted(malformed), "synthetic_rebases": sorted(valid),
             "rejected_originals": ["/bin/ls", "/usr/bin/wc"], "closed_reader_error": True,
             "iso_sha256": hashlib.sha256((ROOT / "build/darwin/minik.iso").read_bytes()).hexdigest(),
             "cpus": int(os.environ.get("CPUS", "2"))}, indent=2) + "\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--guest", metavar="FIXTURES")
    parser.add_argument("--prepare", action="store_true")
    options = parser.parse_args()
    try:
        if options.guest:
            guest(options.guest, options.prepare)
        else:
            host(options.prepare)
    except (OSError, ValueError, AssertionError, subprocess.CalledProcessError) as error:
        parser.exit(1, f"Darwin originals failed: {error}\n")
