#!/usr/bin/env python3
"""Real process cwd and relative shell paths, RAMFS and private v4 disk."""

import runpy
import sys
import tempfile
from pathlib import Path

sys.dont_write_bytecode = True
from smoke import Minik, ROOT, contains, free_pages

provision = runpy.run_path(str(ROOT / "tools/disk-image.py"))["provision"]


def exercise(root, disk=None):
    guest = Minik(network=False, disk=disk)
    try:
        startup = guest.until("minik> ")
        if disk:
            contains(startup, "/data mounted (v4")
        baseline = free_pages(guest.command("mem"))
        assert guest.command("pwd") == "/\nminik> "
        assert guest.command(f"cd {root}") == "minik> "
        assert guest.command("pwd") == f"{root}\nminik> "
        assert guest.command("echo relative > note") == "minik> "
        assert guest.command("echo second >> ./note") == "minik> "
        assert guest.command("cat note | wc -lc") == "2 16 -\nminik> "
        assert guest.command("wc -c < ./note") == "16 -\nminik> "
        assert guest.command("../bin/echo executable") == "executable\nminik> "
        assert guest.command("python -c print(open('note').read())") == (
            "relative\nsecond\n\nminik> ")
        assert guest.command("mkdir nested") == "minik> "
        assert guest.command(
            "python -c open('script','w').write("
            "'cd nested\\necho scripted > result\\ncd ..\\ncat nested/result')"
        ) == "minik> "
        assert guest.command("source ./script") == "scripted\nminik> "
        assert guest.command("pwd") == f"{root}\nminik> "
        assert guest.command("set DIR=nested") == "minik> "
        assert guest.command("cd ${DIR}") == "minik> "
        assert guest.command("pwd") == f"{root}/nested\nminik> "
        assert guest.command("cd ..") == "minik> "
        for command in ("cd absent", "cd note", "cd /missing"):
            contains(guest.command(command), "sh: cd:")
            assert guest.command("pwd") == f"{root}\nminik> "
        for command in ("pwd extra", "cd nested extra", "cd /tmp/..",
                        "source", "echo x >", "echo x > note extra"):
            contains(guest.command(command), "invalid argument")
        assert guest.command("cd") == "minik> "
        assert guest.command("pwd") == "/\nminik> "
        assert guest.command("cd ..") == "minik> "
        assert guest.command("pwd") == "/\nminik> "
        for _ in range(12):
            guest.command(f"cd {root}")
            assert guest.command("echo stable | cat > repeated") == "minik> "
            assert guest.command("cat repeated") == "stable\nminik> "
        assert free_pages(guest.command("mem")) == baseline
        guest.halt()
    except Exception:
        sys.stderr.write(guest.transcript.decode(errors="replace")[-16000:])
        raise
    finally:
        guest.close()


def main():
    exercise("/tmp")
    with tempfile.TemporaryDirectory(prefix="shell-cwd-", dir=ROOT / "build") as directory:
        disk = Path(directory) / "private.img"
        provision(disk, version=4)
        exercise("/data", disk)
    print("PASS: shell cd/pwd, child cwd inheritance, relative executable/file/redirect/"
          "script paths, failures and reclamation (128 MiB, RAMFS/private v4)")


if __name__ == "__main__":
    main()
