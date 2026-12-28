#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
"""Actual Minik C streams/allocator/format + command sources on a host boundary.

Descriptor I/O is real and deliberately short (7-byte reads/5-byte writes).
Host spawn/wait, fixed test clock, primary identity and retained-page shim are
not guest/kernel evidence. Run in the ARM minik-storage-dev image, without VM.
"""
import os
import json
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[2]
os.chdir(ROOT)
OUT = ROOT / "build/basic/host"
OUT.mkdir(parents=True, exist_ok=True)
CC = os.environ.get("HOST_CC", "cc")
OBJCOPY = os.environ.get("HOST_OBJCOPY", "objcopy")
FLAGS = ["-std=c11", "-O2", "-g", "-fno-builtin", "-ffreestanding", "-nostdinc",
         "-Iuser/c/include", "-Iuser/c/upstream/sbase", "-Iuser/basic-tools",
         "-isystem", subprocess.check_output([CC, "-print-file-name=include"], text=True).strip()]


def run(*args):
    subprocess.run(args, check=True)


objects = []
symbols = {"errno", "open", "close", "read", "write", "lseek", "perror", "stat",
           "getcwd", "dup2", "waitpid", "puts"}
for module in ["memory", "strings", "ctype", "stdio", "format", "convert",
               "environment", "time", "paths", "getopt", "locale"]:
    obj = OUT / (module + ".o")
    run(CC, *FLAGS, "-c", f"user/c/{module}.c", "-o", str(obj))
    objects.append(obj)
    for line in subprocess.check_output(["nm", "-g", "--defined-only", obj], text=True).splitlines():
        symbols.add(line.split()[-1])
mapping = OUT / "symbols"
mapping.write_text("".join(f"{s} test_{s}\n" for s in sorted(symbols)))
for obj in objects:
    run(OBJCOPY, "--redefine-syms", str(mapping), str(obj))
for name, source, flags in [
    ("boundary", "tools/c-runtime-host.c", ["-Dminik_c_syscall=basic_base_syscall"]),
    ("native-boundary", "user/basic-tools/host.c", []),
]:
    obj = OUT / (name + ".o")
    run(CC, "-std=c11", "-O2", *flags, "-c", source, "-o", str(obj))
    objects.append(obj)

support = []
for source in sorted((ROOT / "user/c/upstream/sbase").glob("lib*/*.c")):
    obj = OUT / (source.parent.name + "-" + source.stem + ".o")
    run(CC, *FLAGS, "-c", str(source), "-o", str(obj))
    run(OBJCOPY, "--redefine-syms", str(mapping), str(obj))
    support.append(obj)
archive = OUT / "sbase.a"
run("ar", "rcs", str(archive), *(str(o) for o in support))
for source in [ROOT / "user/basic-tools/native.c", ROOT / "user/basic-tools/host-stdio.c",
               *sorted((ROOT / "user/basic-tools/sbase/libutil").glob("*.c"))]:
    obj = OUT / ("basic-" + source.stem + ".o")
    run(CC, *FLAGS, "-c", str(source), "-o", str(obj))
    run(OBJCOPY, "--redefine-syms", str(mapping), str(obj))
    objects.append(obj)

binaries = {}
for name in ["cut", "tr", "uniq", "tee", "printf", "env", "which", "date", "xargs"]:
    source = ROOT / "user/basic-tools" / ("xargs.c" if name == "xargs" else f"sbase/{name}.c")
    obj, binary = OUT / (name + "-command.o"), OUT / name
    run(CC, *FLAGS, "-c", str(source), "-o", str(obj))
    run(OBJCOPY, "--redefine-syms", str(mapping), str(obj))
    run(CC, str(obj), *(str(o) for o in objects), str(archive), "-lm",
        "-Wl,--wrap=test_write,--wrap=test_close", "-o", str(binary))
    binaries[name] = binary

cases = 0


def check(name, args=(), data=b"", expected=b"", status=0, failure=False, env=None):
    global cases
    r = subprocess.run([binaries[name], *args], input=data, stdout=subprocess.PIPE,
                       stderr=subprocess.PIPE, timeout=20, env=env)
    if (failure and (r.returncode == 0 or not r.stderr)) or (
            not failure and (r.returncode != status or r.stdout != expected)):
        raise AssertionError((name, args, r.returncode, r.stdout, r.stderr, expected))
    cases += 1


check("cut", ["-c", "2-3"], "aé日z\n".encode(), "é日\n".encode())
check("cut", ["-b", "2-3"], "aé日z\n".encode(), "é\n".encode())
check("cut", ["-f", "2,4", "-d", ":"], b"a:b:c:d\nplain\n", b"b:d\nplain\n")
check("cut", ["-f", "2", "-s"], b"plain\na\tb\n", b"b\n")
check("cut", ["-b", "1,2-3,3-"], b"abcdef\n", b"abcdef\n")
for value in ["", "0", "2-1", "1-0", "1,", ",1", "18446744073709551616", "+1"]:
    check("cut", ["-b", value], failure=True)
check("tr", ["a-z", "A-Z"], b"hello\n", b"HELLO\n")
check("tr", ["é", "日"], "é é\n".encode(), "日 日\n".encode())
check("tr", ["-d", "a"], b"banana\n", b"bnn\n")
check("tr", ["-s", "\\0"], b"\0\0a\0\0", b"\0a\0")
check("tr", ["-s", " "], b" a  b   c\n", b" a b c\n")
check("tr", ["[:lower:]", "[:upper:]"], b"Hello\n", b"HELLO\n")
check("tr", ["a", "[b*18446744073709551616]"], failure=True)
check("uniq", [], b"a\na\nb\nb\na\n", b"a\nb\na\n")
check("uniq", ["-c"], b"a\na\nb\n", b"      2 a\n      1 b\n")
check("uniq", ["-d"], b"a\na\nb\n", b"a\n")
check("uniq", ["-f", "1"], b"a x\nb x\nc y\n", b"a x\nc y\n")
check("printf", ["%s:%04d:%.2f\\n", "ok", "7", "1.25"], expected=b"ok:0007:1.25\n")
check("printf", ["%.*e|%.3g\\n", "2", "1000", "0.125"], expected=b"1.00e+03|0.125\n")
check("printf", ["%s\\n", "a", "b"], expected=b"a\nb\n")
check("printf", ["%b", "a\\0b"], expected=b"a\0b")
check("printf", ["%b", "a\\cignored"], expected=b"a")
for fmt in ["%a", "%n", "%", "%.2147483647f"]:
    check("printf", [fmt, "1"], failure=True)
check("date", ["-u", "-d", "0", "+%F %T %Z %s"], expected=b"1970-01-01 00:00:00 UTC 0\n")
check("date", ["-d", "951782400", "+%F %j"], expected=b"2000-02-29 060\n")
check("date", ["+"], expected=b"\n")
check("date", ["+%Q"], failure=True)
check("date", ["010112002026"], failure=True)
check("env", ["-i", "A=one", "B="], expected=b"A=one\nB=\n")
check("env", ["-u", "EMPTY"], expected=b"PATH=/bin\n")
check("env", ["-i", "=x"], failure=True)
check("env", ["/bin/echo", "a b", "c"], expected=b"a b c\n")
check("env", ["/bin/false"], status=1)
check("env", ["/minik-absent-command"], status=127)
check("which", ["/bin/echo"], expected=b"/bin/echo\n")
check("which", ["echo"], expected=b"/bin/echo\n")
check("which", ["minik-absent-command"], status=2)
check("xargs", ["-n", "2"], b"one two three\n", b"one two\nthree\n")
check("xargs", ["-n", "1", "/usr/bin/printf", "<%s>\\n"],
      b"'a b' \"\" c\\ d\n", b"<a b>\n<>\n<c d>\n")
check("xargs", ["-0", "-n", "1", "/usr/bin/printf", "<%s>\\n"],
      b"a b\0\0quote'\\\0", b"<a b>\n<>\n<quote'\\>\n")
check("xargs", [], expected=b"\n")
check("xargs", ["-r"])
check("xargs", ["-E", "STOP"], b"a STOP ignored\n", b"a\n")
check("xargs", ["-s", "18"], b"aa bb cc dd ee\n", b"aa bb\ncc dd\nee\n")
check("xargs", ["-n", "128"], failure=True)
for data in [b"'unterminated", b"backslash\\", b"a\0b", b"x" * 512, b"\xff"]:
    check("xargs", [], data, failure=True)
check("xargs", ["/bin/false"], b"a\n", status=123)
check("xargs", ["/bin/sh", "-c", "exit 255"], b"a\n", status=124)
check("xargs", ["/minik-absent-command"], b"a\n", status=127)
check("xargs", ["-n", "1"], "é 日\n".encode(), "é\n日\n".encode())
check("xargs", ["-x", "-s", "18"], b"aa bb cc\n", failure=True)
check("xargs", [], b"x" * 501 + b"\n", b"x" * 501 + b"\n")
check("xargs", ["-0"], b"\0" * 128, b" " * 126 + b"\n\n")
check("xargs", [], "\ufffd\n".encode(), "\ufffd\n".encode())
with tempfile.TemporaryDirectory(prefix="fixtures-", dir=OUT) as temp:
    path = str(Path(temp) / "tee")
    check("tee", [path], b"streaming\n" * 1000, b"streaming\n" * 1000)
    assert Path(path).read_bytes() == b"streaming\n" * 1000
    check("tee", ["-a", path], b"tail\n", b"tail\n")
    assert Path(path).read_bytes().endswith(b"streaming\ntail\n")
    check("tee", ["-i"], failure=True)
    check("which", [path], status=2)
    check("tee", [str(Path(temp) / "missing" / "file")], b"still stdout\n",
          b"still stdout\n", status=1)
    check("cut", ["-b", "1", temp], failure=True)
    check("uniq", [temp], failure=True)
    check("cut", ["-b", "1"], b"x" * (2 * 1024 * 1024), failure=True)
    check("tee", [path], b"x\n", failure=True,
          env={**os.environ, "BASIC_CLOSE_ERROR": "1"})
for name, args in [("tee", []), ("printf", ["%s", "x"]), ("tr", ["a", "b"]),
                   ("cut", ["-b", "1"]), ("uniq", [])]:
    check(name, args, b"a\n", failure=True, env={**os.environ, "BASIC_ZERO_WRITE": "1"})
print(f"basic tools: {cases} actual-source C host cases PASS (short real I/O; no guest evidence)")

built = subprocess.run(
    ["cargo", "build", "--offline", "-p", "minik-abi", "--config",
     'profile.dev.panic="unwind"', "--message-format=json"],
    check=True, stdout=subprocess.PIPE, text=True)
artifacts = [
    Path(name) for line in built.stdout.splitlines()
    for message in [json.loads(line)]
    if message.get("reason") == "compiler-artifact" and message["target"]["name"] == "minik_abi"
    for name in message["filenames"] if name.endswith(".rlib")]
if len(artifacts) != 1:
    raise AssertionError(artifacts)
du = (ROOT / "user/basic-tools/du.rs").read_text()
df = (ROOT / "user/basic-tools/df.rs").read_text()
# Extract intact functions, omitting only the no_std startup and du argv front end.
harness = (ROOT / "user/basic-tools/rust-host.rs").read_text()
harness += f'\n#[path="{ROOT}/user/src/filetools.rs"] pub mod filetools;\n'
harness += f'\n#[path="{ROOT}/user/src/buffer.rs"] pub mod buffer;\n'
harness += du[du.index("fn report("):du.index("fn main(")]
harness += df[df.index("fn main("):].replace("fn main(", "fn df_main(", 1)
source = OUT / "rust-rules.rs"
source.write_text(harness)
binary = OUT / "rust-rules"
run("rustc", "--test", "--edition=2021", str(source), "--extern",
    f"minik_abi={artifacts[0]}", "-o", str(binary))
with tempfile.TemporaryDirectory(prefix="rust-fixtures-", dir=OUT) as temp:
    subprocess.run([binary, "actual_storage_algorithms", "--test-threads=1"], check=True,
                   env={**os.environ, "BASIC_RUST_FIXTURES": str(Path(temp) / "root")})
print("basic tools: actual-source du/df host boundary cases PASS (not native storage evidence)")
