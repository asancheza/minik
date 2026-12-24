#!/usr/bin/env python3
"""Boot the actual Minik ring-3 MicroPython ELF, without guest networking."""

import sys

sys.dont_write_bytecode = True

from smoke import Minik, contains, free_pages


def send(guest, text):
    guest.process.stdin.write(text.encode())
    guest.process.stdin.flush()


def repl_line(guest, text, prompt=">>> "):
    send(guest, text + "\r")
    # Remove echoed input; assertions must be satisfied by interpreter output.
    return guest.until(prompt).split("\n", 1)[1]


def main():
    guest = Minik(network=False)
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
        contains(guest.command("echo shell-still-running"), "shell-still-running\n")
        guest.halt()
        print("PASS: real MicroPython arithmetic, functions, exceptions, RAMFS scripts, "
              "REPL, GC, exhaustion, stack guard and process reclamation")
    except Exception:
        sys.stderr.write(guest.transcript.decode(errors="replace"))
        raise
    finally:
        guest.close()


if __name__ == "__main__":
    main()
