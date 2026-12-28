#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
"""Native host algorithm/stream tests with explicitly renamed runtime symbols.

The shim models retained pages and performs real host descriptor I/O in short
chunks. It is not guest evidence, does not execute int80 and cannot validate the
native filesystem, permissions, allocation quota, FPU save/restore or ABI.
"""
import os
import shlex
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
os.chdir(ROOT)
OUT = ROOT / "build/c/host"
OUT.mkdir(parents=True, exist_ok=True)
CC = os.environ.get("HOST_CC", "cc")
OBJCOPY = os.environ.get("HOST_OBJCOPY", "objcopy")
RUNNER = shlex.split(os.environ.get("C_RUNTIME_RUNNER", ""))


def run(*args, **kwargs):
    return subprocess.run(args, check=True, **kwargs)


flags = ["-std=c11", "-O2", "-g", "-fno-builtin", "-ffreestanding",
         "-nostdinc", "-Iuser/c/include", "-isystem",
         subprocess.check_output([CC, "-print-file-name=include"], text=True).strip()]
modules = ["memory", "strings", "ctype", "stdio", "format", "convert",
           "environment", "time", "paths", "getopt", "locale"]
if subprocess.check_output([CC, "-dumpmachine"], text=True).startswith("x86_64"):
    modules.append("math")
objects = []
symbols = {"errno", "open", "close", "read", "write", "lseek", "perror", "stat", "getcwd", "dup2"}
for module in modules:
    obj = OUT / f"{module}.o"
    run(CC, *flags, "-c", f"user/c/{module}.c", "-o", str(obj))
    objects.append(obj)
    for line in subprocess.check_output(["nm", "-g", "--defined-only", str(obj)], text=True).splitlines():
        symbols.add(line.split()[-1])
if "math" in modules:
    math_source = Path("user/c/upstream/musl-math")
    for source in sorted(math_source.glob("*.c")):
        obj = OUT / ("musl-" + source.stem + ".o")
        run(CC, *flags, "-I" + str(math_source), "-Dpow=minik_math_pow",
            "-c", str(source), "-o", str(obj))
        objects.append(obj)
        for line in subprocess.check_output(["nm", "-g", "--defined-only", str(obj)], text=True).splitlines():
            symbols.add(line.split()[-1])
mapping = OUT / "symbols"
mapping.write_text("".join(f"{s} test_{s}\n" for s in sorted(symbols)))
for obj in objects:
    run(OBJCOPY, "--redefine-syms", str(mapping), str(obj))
shim = OUT / "shim.o"
run(CC, "-std=c11", "-O2", "-c", "tools/c-runtime-host.c", "-o", str(shim))


def build(source, name, extra=()):
    obj = OUT / f"{name}.o"
    run(CC, *flags, "-c", source, "-o", str(obj))
    run(OBJCOPY, "--redefine-syms", str(mapping), str(obj))
    binary = OUT / name
    run(CC, str(obj), *(str(o) for o in extra), *(str(o) for o in objects),
        str(shim), "-o", str(binary))
    return binary


unit = build("tools/c-runtime-unit.c", "unit")
if "math" in modules:
    numerical = OUT / "numerical"
    run(CC, "-std=c11", "-O2", "-fno-builtin", "tools/c-numerical-host.c",
        *(str(o) for o in objects), str(shim), "-lm", "-o", str(numerical))
    run(*RUNNER, str(numerical))
    if sys.argv[1:] == ["--numerical-only"]:
        run(*RUNNER, str(unit), "--numerical-stream")
        raise SystemExit(0)

result = subprocess.run([*RUNNER, unit])
if result.returncode:
    raise SystemExit(f"runtime unit failed: {result.returncode}")

sbase = Path("user/c/upstream/sbase")
support = []
for source in sorted(sbase.glob("lib*/*.c")):
    obj = OUT / (source.parent.name + "-" + source.stem + ".o")
    run(CC, *flags, "-c", str(source), "-o", str(obj))
    run(OBJCOPY, "--redefine-syms", str(mapping), str(obj))
    support.append(obj)
archive = OUT / "sbase.a"
run("ar", "rcs", str(archive), *(str(o) for o in support))
wc = build(str(sbase / "wc.c"), "c-wc", [archive])
sort = build(str(sbase / "sort.c"), "c-sort", [archive])


def check(binary, args, data, expected, status=0):
    r = subprocess.run([*RUNNER, binary, *args], input=data, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    if r.returncode != status or r.stdout != expected:
        raise AssertionError((args, r.returncode, r.stdout, r.stderr, expected))


check(wc, [], b"hello world\nx", b"1 3 13\n")
check(wc, ["-m"], "á 日\n".encode(), b"4\n")
check(wc, ["-c"], "á 日\n".encode(), b"7\n")
check(wc, ["-c"], b"\xc3\n", b"2\n")
check(wc, ["-l"], b"\xc3\n", b"1\n")
check(wc, ["-m"], b"\xc3", b"0\n")
check(sort, [], b"z\nb\na\nb", b"a\nb\nb\nz\n")
check(sort, ["-nu"], b"10\n2\n-1\n2\n", b"-1\n2\n10\n")
check(sort, ["-r"], b"a\nz\n", b"z\na\n")
check(sort, ["-k", "2,2"], b"b 1\na 2\n", b"b 1\na 2\n")
check(sort, ["-c"], b"", b"")
check(sort, ["-C"], b"b\na\n", b"", 1)
check(wc, ["build/c/absent-input"], b"", b"", 1)
check(sort, ["build/c/absent-input"], b"", b"", 2)
target = "build/c/host-sort-output"
check(sort, ["-o", target], b"b\na\n", b"")
assert Path(target).read_bytes() == b"a\nb\n"
empty = Path("build/c/host-empty")
empty.write_bytes(b"")
check(sort, ["-c", str(empty), target], b"", b"")
for name in ["build/c/host-stream", target, str(empty)]:
    Path(name).unlink()
print("C runtime host: allocation/reuse/OOM, short I/O/EOF/errors, format, conversion, UTF and upstream tools PASS")
