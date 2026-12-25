#!/usr/bin/env python3
"""Real argv/env/PATH and opt-in cooked foreground console checks."""
import re
import sys
import importlib.util
from pathlib import Path
import runpy
import tempfile
import time
import shutil
from smoke import Minik, ROOT, USER_ELFS, contains, free_pages


def exercise(cpus):
    guest = Minik(network=False, cpus=cpus)

    def command(text):
        return guest.command(text)

    def input_command(text, data, marker="shellterm: input-ready", delay=0):
        guest.process.stdin.write(text.encode() + b"\r")
        guest.process.stdin.flush()
        guest.until(marker)
        if delay:
            time.sleep(delay)
        guest.process.stdin.write(data)
        guest.process.stdin.flush()
        return guest.until("minik> ")

    try:
        guest.until("minik> ", timeout=120)
        contains(command("terminal"), "terminal raw")
        contains(command("export X=value | cat"), "invalid argument")
        baseline = free_pages(command("mem"))
        output = command('probe shellterm-args "a b" \'\' c\\ d')
        for text in ("arg 2 3 [a b]", "arg 3 0 []", "arg 4 3 [c d]",
                     'raw [probe shellterm-args "a b" \'\' c\\ d]'):
            contains(output, text)
        contains(command("probe shellterm-native"), "exact cleanup OK")
        contains(input_command("probe shellterm-jail-controller", b"ab", "shellterm: jail-mode-ready"),
                 "jail entry clears old controller mode/input OK")
        command("export TEST=hello world")
        contains(command("probe shellterm-args"), "env [TEST=hello world]")
        contains(command("control jail /bin 1001 77 0 /probe shellterm-jail"),
                 "jailed vector/environment/root contract OK")
        command("set LOCAL=exported")
        command("export LOCAL")
        contains(command("probe shellterm-args"), "env [LOCAL=exported]")
        command("unset TEST")
        assert "env [TEST=" not in command("probe shellterm-args")
        command("export PATH=/missing:/bin")
        contains(command("probe shellterm-args ''"), "arg 2 0 []")
        command("export PATH=")
        contains(command("probe shellterm-args"), "not found")
        contains(command("/bin/probe shellterm-args"), "arg 0 10 [/bin/probe]")
        command("export PATH=/bin")
        command("write /tmp/probe not-an-ELF")
        command("export PATH=/tmp:/bin")
        contains(command("probe shellterm-args"), "permission denied")
        command("control chmod 755 /tmp/probe")
        contains(command("probe shellterm-args"), "invalid argument")
        command("export PATH=" + ":".join(["/bin"] * 9))
        contains(command("probe shellterm-args"), "input too large")
        command("export PATH=/bin")
        command("cd /bin")
        command("export PATH=.")
        contains(command("probe shellterm-args"), "arg 0 5 [probe]")
        command("cd /")
        command("export PATH=/bin")
        command("python -c open('/tmp/quoted name','w').write('filename')")
        contains(command('probe shellterm-open "/tmp/quoted name"'), "opened [filename]")
        contains(command('probe shellterm-args "/tmp/quoted name"'), "arg 2 16 [/tmp/quoted name]")
        assert command("python -c print('a & b', 1 & 3)").startswith("a & b 1\n")
        # Raw original READ_KEY API keeps Ctrl-C as a byte, even after opt-in.
        contains(input_command("probe shellterm-raw", b"\x03", "shellterm: raw-ready"), "shellterm: key 3")
        contains(input_command("probe shellterm-timed", b"T", "shellterm: timed-ready"),
                 "timed 1 [T]")
        command("terminal cooked")
        contains(input_command("probe shellterm-timed", b"\x04", "shellterm: timed-ready"),
                 "timed 0 []")
        contains(input_command("probe shellterm-timedwait", b"\x03", "shellterm: timed-ready"),
                 "exit status 137")
        contains(input_command("probe shellterm-boundary", b"ab", "shellterm: boundary-ready"),
                 "buffered cooked bytes retained in raw OK")
        contains(input_command("probe shellterm-boundary-eof", b"\x04", "shellterm: boundary-ready"),
                 "pending EOF retained OK")
        contains(input_command("probe shellterm-raw", b"R", "shellterm: raw-ready"), "shellterm: key 82")
        contains(input_command("probe shellterm-read", b"ab\x7fc\r"), "read 3 [ac\n]")
        contains(input_command("probe shellterm-read", b"short\x04"), "read 5 [short]")
        contains(input_command("probe shellterm-read", b"\x04"), "read 0 []")
        contains(input_command("probe shellterm-read", b"x" * 275 + b"\r"), "read 256 [")
        # File/pipe reads are not line-disciplined.
        command("echo bytes > /tmp/input")
        contains(command("probe shellterm-read < /tmp/input"), "read 6 [bytes\n]")
        command("export TEST=hello world")
        job = command("python -c while True: pass &")
        match = re.search(r"\[(\d+)\] (\d+)", job)
        assert match, job
        job_id, background_pid = match.groups()
        for index in range(8):
            output = input_command(
                "python -c while True: pass | cat | cat",
                b"unread line\r" + b"x" * 275 + b"\x03" if index == 0 else b"\x03",
                "python -c while True: pass | cat | cat")
            contains(output, "exit status 137")
            contains(command("jobs"), f"[{job_id}] running {background_pid}")
        contains(input_command(
            "echo startup | python -c print('tail-ready'); exec('while True: pass')",
            b"\x03", "tail-ready"),
            "exit status 137")
        output = input_command(
            "probe shellterm-producer | python -c print('tail-ready'); exec('while True: pass')",
            b"\x03", "shellterm: producer-done", delay=0.25)
        assert output.count("exit status 137") == 1, output
        command(f"kill %{job_id}")
        command("jobs")
        contains(input_command("cat", b"\x04", "cat"), "minik> ")
        # Foreground job promotion and cancellation use the same ownership path.
        job = command("python -c while True: pass | cat &")
        match = re.search(r"\[(\d+)\]", job)
        assert match, job
        contains(input_command(f"fg %{match[1]}", b"\x03", f"fg %{match[1]}"), "exit status 137")
        command("jobs")
        assert free_pages(command("mem")) == baseline
        # EOF shell restart also cleans up outstanding background direct children.
        command("python -c while True: pass &")
        guest.process.stdin.write(b"\x04")
        guest.process.stdin.flush()
        guest.until("Minik shell.")
        guest.until("minik> ")
        assert free_pages(command("mem")) == baseline
        contains(command("terminal"), "terminal raw")
        guest.halt()
        print(f"PASS shell terminal: CPUs={cpus}, 128 MiB, argv/env/PATH, cooked EOF/editing, "
              "all-stage Ctrl-C, background exclusion, raw compatibility, exact cleanup")
    except Exception:
        sys.stderr.write(guest.transcript.decode(errors="replace")[-24000:])
        raise
    finally:
        guest.close()


def disk(cpus, late=False):
    spec = importlib.util.spec_from_file_location("disk_progress", ROOT / "tools/io-disk-progress.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    provision = runpy.run_path(str(ROOT / "tools/disk-image.py"))["provision"]
    with tempfile.TemporaryDirectory(prefix="shell-terminal-disk-", dir=ROOT / "build") as directory:
        root = Path(directory)
        image = root / "private.img"
        provision(image)
        guest = Minik(cpus=cpus, network=False, disk=f"blkdebug::{image}", qmp=root / "qmp.sock")
        monitor = None
        try:
            guest.until("minik> ", timeout=120)
            guest.command("terminal cooked")
            guest.command("touch /data/terminal-drain")
            baseline = free_pages(guest.command("mem"))
            monitor = module.Monitor(root / "qmp.sock")
            monitor.hmp('qemu-io data "break pwritev terminal-held"')
            guest.process.stdin.write(
                b"python -c open('/data/terminal-drain','w').write('ordered terminal drain') | cat\r")
            guest.process.stdin.flush()
            guest.until("blkdebug: Suspended request 'terminal-held'")
            monitor.hmp('qemu-io data "wait_break terminal-held"')
            guest.process.stdin.write(b"\x03")
            guest.process.stdin.flush()
            guest.until("^C")
            if not late:
                monitor.hmp('qemu-io data "resume terminal-held"')
            output = guest.until("minik> ", timeout=12)
            contains(output, "exit status 137")
            assert free_pages(guest.command("mem")) == baseline
            for _ in range(3):
                contains(guest.command("probe io"), "descriptor")
            if late:
                monitor.hmp('qemu-io data "resume terminal-held"')
                contains(guest.command("disk"), "timed out")
                contains(guest.command("write /data/terminal-drain forbidden"), "timed out")
            else:
                contains(guest.command("disk"), "mounted=1")
            assert free_pages(guest.command("mem")) == baseline
            guest.halt()
            print(f"PASS shell terminal disk: CPUs={cpus}, foreground Ctrl-C, "
                  f"{'late DMA quarantine' if late else 'active commit drain'}, exact frames")
        except Exception:
            sys.stderr.write(guest.transcript.decode(errors="replace")[-24000:])
            raise
        finally:
            if monitor:
                monitor.close()
            guest.close()


def typeahead():
    spec = importlib.util.spec_from_file_location("disk_progress", ROOT / "tools/io-disk-progress.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    provision = runpy.run_path(str(ROOT / "tools/disk-image.py"))["provision"]
    upgrade = runpy.run_path(str(ROOT / "tools/upgrade-image.py"))["upgrade"]
    with tempfile.TemporaryDirectory(prefix="shell-typeahead-", dir=ROOT / "build") as directory:
        root = Path(directory)
        empty = root / "empty.img"
        provision(empty)
        guest = Minik(network=False, cpus=1, disk=empty)
        try:
            guest.until("minik> ", timeout=120)
            guest.halt()
        finally:
            guest.close()
        seed = root / "seed.img"
        upgrade(empty, seed, additions=[f"/data/slow-probe={USER_ELFS / 'probe'}"])
        for cpus in (1, 2, 4):
            for event, data in (("eof", b"\x04"), ("cancel", b"\x03")):
                image = root / f"case-{cpus}-{event}.img"
                shutil.copyfile(seed, image)
                guest = Minik(cpus=cpus, network=False, disk=f"blkdebug::{image}",
                              qmp=root / f"qmp-{cpus}-{event}.sock")
                monitor = None
                try:
                    guest.until("minik> ", timeout=120)
                    guest.command("terminal cooked")
                    baseline = free_pages(guest.command("mem"))
                    monitor = module.Monitor(root / f"qmp-{cpus}-{event}.sock")
                    monitor.hmp('qemu-io data "break read_aio held-exec"')
                    mode = "shellterm-read" if event == "eof" else "shellterm-loop"
                    guest.process.stdin.write(f"cat | /data/slow-probe {mode}\r".encode())
                    guest.process.stdin.flush()
                    guest.until("blkdebug: Suspended request 'held-exec'", timeout=10)
                    monitor.hmp('qemu-io data "wait_break held-exec"')
                    guest.process.stdin.write(data)
                    guest.process.stdin.flush()
                    time.sleep(0.1)
                    monitor.hmp('qemu-io data "resume held-exec"')
                    output = guest.until("minik> ", timeout=12)
                    if event == "eof":
                        contains(output, "shellterm: read 0 []")
                        assert "exit status" not in output, output
                    else:
                        assert output.count("exit status 137") == 2, output
                    assert "busy" not in output.lower(), output
                    contains(guest.command("echo recovered"), "recovered\n")
                    assert free_pages(guest.command("mem")) == baseline
                    guest.halt()
                    print(f"PASS shell typeahead: CPUs={cpus}, real held ELF read, {event}, "
                          "owner-safe raw restoration, controller recovery, exact frames")
                except Exception:
                    sys.stderr.write(guest.transcript.decode(errors="replace")[-24000:])
                    raise
                finally:
                    if monitor:
                        monitor.close()
                    guest.close()


if __name__ == "__main__":
    for cpus in (1, 2, 4):
        exercise(cpus)
        disk(cpus)
        disk(cpus, late=True)
    typeahead()
