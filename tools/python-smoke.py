#!/usr/bin/env python3
"""Boot the actual Minik ring-3 MicroPython ELF, without guest networking."""

import sys

sys.dont_write_bytecode = True

from smoke import Minik, ROOT, contains, free_pages


def send(guest, text):
    guest.process.stdin.write(text.encode())
    guest.process.stdin.flush()


def repl_line(guest, text, prompt=">>> "):
    send(guest, text + "\r")
    # Remove echoed input; assertions must be satisfied by interpreter output.
    return guest.until(prompt).split("\n", 1)[1]


def check_package_example(guest):
    fixtures = {
        "/tmp/calc.py": "def twice(value): return value*2",
        "/tmp/greeting/__init__.py": "from .message import text",
        "/tmp/greeting/message.py": "text='hello from a guest package'",
    }
    assert guest.command("mkdir /tmp/greeting") == "minik> "
    for path, source in fixtures.items():
        assert guest.command(f"write {path} {source}") == "minik> "
    contains(guest.command("python -c import calc,greeting; print(greeting.text,calc.twice(21))"),
             "hello from a guest package 42\n")


def check_imports(guest, baseline):
    fixtures = {
        "/tmp/mathmod.py": "print('module-init'); answer=42",
        "/tmp/pkg/__init__.py": "from .core import answer; print('package-init')",
        "/tmp/pkg/helper.py": "offset=2",
        "/tmp/pkg/core.py": "from .nested.leaf import value; answer=value+2",
        "/tmp/pkg/nested/__init__.py": "from .. import helper; offset=helper.offset",
        "/tmp/pkg/nested/leaf.py": "from ..helper import offset; value=38+offset",
        "/tmp/apps/near.py": "value=73",
        "/tmp/apps/run.py": "import near,sys; print(near.value,__file__,sys.path)",
        "/tmp/alt/mathmod.py": "answer=99",
        "/tmp/bad.py": "def broken(:)",
        "/tmp/failing.py": "raise ImportError('inside-module')",
        "/tmp/memory.py": "a=[0]*1000000",
        "/tmp/compiled.mpy": "not a supported source module",
    }
    for path in ("/tmp/pkg", "/tmp/pkg/nested", "/tmp/apps", "/tmp/alt"):
        assert guest.command(f"mkdir {path}") == "minik> "
    for path, source in fixtures.items():
        assert guest.command(f"write {path} {source}") == "minik> "

    contains(guest.command("python -c import sys; print(sys.path)"), "['/tmp']\n")
    output = guest.command(
        "python -c import mathmod,sys; import mathmod; "
        "print(mathmod.answer,mathmod.__file__,sys.modules['mathmod'] is mathmod)")
    contains(output, "42 /tmp/mathmod.py True\n")
    assert output.count("module-init\n") == 1
    output = guest.command(
        "python -c import pkg,pkg.core; from pkg.nested import leaf; import pkg; "
        "print(pkg.answer,leaf.value,pkg.nested.offset,pkg.__file__)")
    contains(output, "42 40 2 /tmp/pkg/__init__.py\n")
    assert output.count("package-init\n") == 1
    contains(guest.command("python /tmp/apps/run.py"),
             "73 /tmp/apps/run.py ['/tmp/apps', '/tmp']\n")
    contains(guest.command(
        "python -c import sys; sys.path=['/tmp/alt']; import mathmod; print(mathmod.answer)"),
        "99\n")
    contains(guest.command(
        "python -c import sys; sys.path=['/','/tmp/']; import mathmod; print(mathmod.answer)"),
        "42\n")
    contains(guest.command(
        "python -c import sys; sys.path=[]; import mathmod"), "ImportError")
    contains(guest.command(
        "python -c import sys; sys.path=['/tmp/mathmod.py']; import missing"), "OSError: 5")
    contains(guest.command(
        "python -c import sys; sys.path=['/tmp/../tmp']; import mathmod"), "OSError: 1")
    contains(guest.command(
        "python -c import sys; sys.path=['/'+'a'*129]; import mathmod"), "OSError: 1")
    for path in ("relative", ""):
        contains(guest.command(
            f"python -c import sys; sys.path=['{path}']; import mathmod"),
            "ValueError: import paths must be absolute")
    # A missing optional disk is an I/O error, not a missing Python module.
    contains(guest.command(
        "python -c import sys; sys.path=['/data/lib']; import missing"), "OSError: 80")
    for name in ("missing", "compiled"):
        output = guest.command(f"python -c import {name}")
        contains(output, "ImportError")
        contains(output, "sh: exit status 1")
    for name, error in (("bad", "SyntaxError"), ("failing", "ImportError: inside-module"),
                        ("memory", "MemoryError")):
        output = guest.command(f"python -c import {name}")
        contains(output, f"/tmp/{name}.py")
        contains(output, error)
    contains(guest.command("python -c from . import mathmod"), "ImportError")

    # Both reader chunks and a full backend file must reach the upstream lexer.
    assert guest.command(
        "python -c f=open('/tmp/large.py','w'); "
        "f.write('#'+'x'*4069+'\\nprint(314159); value=2718'); f.close()") == "minik> "
    contains(guest.command("wc -c /tmp/large.py"), "4096 /tmp/large.py")
    contains(guest.command("python /tmp/large.py"), "314159\n")
    contains(guest.command("python -c import large; print(large.value)"), "314159\n2718\n")
    contains(guest.command(
        "python -c f=open('/tmp/large.py','a'); f.write('x')"), "OSError: 4")
    # The syntax error at the last byte must not be hidden by a source prefix cap.
    assert guest.command(
        "python -c f=open('/tmp/large.py','w'); "
        "f.write('#'+'x'*4093+'\\n('); f.close()") == "minik> "
    contains(guest.command("python -c import large"), "SyntaxError")
    contains(guest.command("python /tmp/large.py"), "SyntaxError")

    # The existing file/pipe-driven REPL can import too; no host importer is used.
    assert guest.command("echo import mathmod; print(mathmod.answer) > /tmp/input.py") == "minik> "
    contains(guest.command("python < /tmp/input.py"), "42\n")
    contains(guest.command("cat /tmp/input.py | python"), "42\n")
    send(guest, "python\r")
    guest.until(">>> ")
    contains(repl_line(guest, "import mathmod; print(mathmod.answer)"), "42\n")
    repl_line(guest, "import sys,gc")
    # Exercise an unterminated first token as well as later parser failures.
    repl_line(guest, "f=open('/tmp/large.py','w'); f.write(\"'\"+'x'*4095); f.close()")
    loops = (
        "for i in range(40):\n"
        " for name in ('bad','failing','memory','large','missing'):\n"
        "  try:\n"
        "   __import__(name)\n"
        "  except (SyntaxError,ImportError,MemoryError):\n"
        "   pass\n"
        "  else:\n"
        "   raise ValueError('import should fail')\n"
        " import mathmod\n"
        " del sys.modules['mathmod']\n"
        " gc.collect()\n"
        "print('imports-recovered')"
    )
    contains(repl_line(guest, f"exec({loops!r})"), "imports-recovered\n")
    contains(repl_line(guest,
        "print([n for n in ('bad','failing','memory','large','missing') if n in sys.modules])"),
        "[]\n")
    # Exhaust a preallocated holder, release just two blocks, then force the
    # first 4KiB token to run out of memory before the parser owns the reader.
    pressure = (
        "blocks=[None]*300\n"
        "index=0\n"
        "caught=False\n"
        "try:\n"
        " while True:\n"
        "  blocks[index]=bytearray(1024)\n"
        "  index+=1\n"
        "except MemoryError:\n"
        " pass\n"
        "blocks[index-1]=None\n"
        "blocks[index-2]=None\n"
        "gc.collect()\n"
        "try:\n"
        " import large\n"
        "except MemoryError:\n"
        " caught=True\n"
        "blocks=None\n"
        "gc.collect()\n"
        "print('low-memory-import-recovered',caught)"
    )
    contains(repl_line(guest, f"exec({pressure!r})"), "low-memory-import-recovered True\n")
    # All 13 nonstandard descriptors must still be available without relying on GC.
    repl_line(guest, "files=[open('/tmp/mathmod.py') for i in range(13)]")
    contains(repl_line(guest, "__import__('missing')"), "OSError: 26")
    repl_line(guest, "[f.close() for f in files]; files=None; gc.collect()")
    contains(repl_line(guest, "import mathmod; print(mathmod.answer)"), "42\n")
    # Warm the qstr/cache once; repeated imports must not retain parser/reader state.
    repeat = (
        "for i in range(40):\n"
        " del sys.modules['mathmod']\n"
        " import mathmod\n"
        " gc.collect()\n"
    )
    assert repl_line(guest, f"exec({repeat!r})").count("module-init\n") == 40
    repl_line(guest, "gc.collect(); before=gc.mem_free()")
    assert repl_line(guest, f"exec({repeat!r})").count("module-init\n") == 40
    contains(repl_line(guest, "gc.collect(); print(gc.mem_free() >= before-1024)"), "True\n")
    repl_line(guest, "f=open('/tmp/failing.py','w'); f.write('answer=88'); f.close()")
    contains(repl_line(guest, "import failing; print(failing.answer)"), "88\n")
    send(guest, "\x04")
    guest.until("minik> ")
    assert free_pages(guest.command("mem")) == baseline, "import process pages leaked"
    for _ in range(4):
        contains(guest.command("python -c import pkg; print(pkg.answer)"), "42\n")
        contains(guest.command("python -c import bad"), "SyntaxError")
        assert free_pages(guest.command("mem")) == baseline, "import exit pages leaked"


def main():
    guest = Minik(network=False)
    transcript = bytearray()
    try:
        guest.until("minik> ")
        baseline = free_pages(guest.command("mem"))
        contains(guest.command("python -c print(6 * 7)"), "42\n")
        contains(guest.command("python -c print('hello world with spaces')"),
                 "hello world with spaces\n")
        contains(guest.command("python -c print(2**100)"),
                 "1267650600228229401496703205376\n")
        contains(guest.command(
            'python -c exec("def square(x):\\n return x*x\\n'
            'print([square(i) for i in range(5)])")'),
            "[0, 1, 4, 9, 16]\n")
        contains(guest.command(
            'python -c exec("try:\\n 1//0\\nexcept ZeroDivisionError:\\n print(12345)")'),
            "12345\n")
        contains(guest.command("python -c print(1//0)"), "ZeroDivisionError")
        contains(guest.command("python -c print(1//0)"), "sh: exit status 1")
        contains(guest.command("python -c if"), "SyntaxError")
        contains(guest.command("python -c print(1.5)"), "SyntaxError")
        contains(guest.command("python -c import socket"), "ImportError")
        contains(guest.command("python -c import sys; sys.exit(7)"), "sh: exit status 7")
        contains(guest.command("python -c"), "sh: exit status 2")
        contains(guest.command("python --invalid"), "usage:")
        contains(guest.command("python relative.py"), "script path must be absolute")
        contains(guest.command("python /tmp/missing.py"), "OSError")
        contains(guest.command("python /tmp"), "OSError")
        guest.command("write /tmp/demo.py import sys; print('ramfs-script', sum(range(10)), sys.argv)")
        contains(guest.command("python /tmp/demo.py hello world"),
                 "ramfs-script 45 ['/tmp/demo.py', 'hello', 'world']\n")
        guest.command("write /tmp/bad.py raise ValueError('script-failure')")
        failure = guest.command("python /tmp/bad.py")
        contains(failure, "/tmp/bad.py")
        contains(failure, "ValueError: script-failure")
        contains(failure, "sh: exit status 1")

        for _ in range(8):
            contains(guest.command(
                'python -c import gc; a=[str(i) for i in range(1500)]; '
                'gc.collect(); print(len(a), a[1499])'), "1500 1499\n")
            assert free_pages(guest.command("mem")) == baseline, "interpreter pages leaked"
        contains(guest.command(
            'python -c exec("for i in range(3000):\\n a=[i]*100\\nprint(a[0])")'),
            "2999\n")
        contains(guest.command(
            'python -c import gc; exec("def local_roots():\\n'
            ' a=[str(i) for i in range(1000)]\\n gc.collect()\\n'
            ' print(a[999])\\nlocal_roots()")'), "999\n")
        contains(guest.command(
            'python -c exec("def recurse():\\n recurse()\\nrecurse()")'),
            "RuntimeError: maximum recursion depth exceeded")
        contains(guest.command("python -c a=[0]*1000000"), "MemoryError")
        assert free_pages(guest.command("mem")) == baseline

        send(guest, "python\r")
        contains(guest.until(">>> "), "MicroPython 1.24.1 on Minik x86_64")
        contains(repl_line(guest, "6 * 7"), "42\n")
        repl_line(guest, "def square(x):", "... ")
        repl_line(guest, " return x*x", "... ")
        repl_line(guest, "")
        contains(repl_line(guest, "square(9)"), "81\n")
        contains(repl_line(guest, "1//0"), "ZeroDivisionError")
        contains(repl_line(guest, "print('repl-recovered')"), "repl-recovered\n")
        send(guest, "discard_this\x03")
        guest.until(">>> ")
        contains(repl_line(guest, "print('cancel-recovered')"), "cancel-recovered\n")
        send(guest, "\x04")
        guest.until("minik> ")
        assert free_pages(guest.command("mem")) == baseline
        contains(guest.command("control group"), "tasks=3/0 processes=3")
        # Keep the documentation example intact without consuming import-fixture nodes.
        check_package_example(guest)
        assert free_pages(guest.command("mem")) == baseline
        guest.halt()
        transcript.extend(guest.transcript)
        guest.close()
        # Import fixtures use all available nodes; don't retain unrelated scripts.
        guest = Minik(network=False)
        guest.until("minik> ")
        baseline = free_pages(guest.command("mem"))
        contains(guest.command("control group"), "tasks=3/0 processes=3")
        check_imports(guest, baseline)
        contains(guest.command("control group"), "tasks=3/0 processes=3")
        contains(guest.command("echo shell-still-running"), "shell-still-running\n")
        guest.halt()
        print("PASS: real MicroPython arithmetic, functions, exceptions, RAMFS scripts, "
              "REPL, source modules/packages/relative imports, streaming source bounds, "
              "import failure/FD/GC recovery, exhaustion, stack guard and process reclamation")
    except Exception:
        sys.stderr.write((transcript + guest.transcript).decode(errors="replace"))
        raise
    finally:
        guest.close()
        (ROOT / "build/python-test.log").write_bytes(transcript + guest.transcript)


if __name__ == "__main__":
    main()
