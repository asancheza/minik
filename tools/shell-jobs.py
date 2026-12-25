#!/usr/bin/env python3
"""Bounded native shell jobs, real reaping/console transfer and safe cancellation."""

import os
import re
import select
import sys
import time

from smoke import Minik, contains, free_pages


def exercise(cpus):
    guest = Minik(network=False, cpus=cpus)

    def drain():
        output = bytes(guest.pending)
        guest.pending.clear()
        deadline = time.monotonic() + 1
        while time.monotonic() < deadline:
            ready, _, _ = select.select([guest.process.stdout], [], [], 0.15)
            if not ready:
                break
            chunk = os.read(guest.process.stdout.fileno(), 8192)
            assert chunk, "guest exited"
            guest.transcript.extend(chunk)
            output += chunk
        return output.decode(errors="replace").replace("\r", "")

    def command(text):
        drain()
        output = guest.command(text)
        return output + drain()

    def launch(text):
        output = command(text + " &")
        match = re.search(r"\[(\d+)\]((?: \d+)+)\n", output)
        assert match, output
        return int(match[1]), [int(pid) for pid in match[2].split()]

    def completed(job, status):
        deadline = time.monotonic() + 10
        while time.monotonic() < deadline:
            output = command("jobs")
            if f"[{job}] done {status} " in output:
                return output
            time.sleep(0.05)
        raise AssertionError(f"job {job} did not report status {status}")

    try:
        guest.until("minik> ")
        baseline = free_pages(command("mem"))
        for text in ("&", "| &", "echo x | &", "pwd &", "cd /tmp &",
                     "echo 'unterminated &", "fg 1", "kill %0", "jobs extra"):
            contains(command(text), "invalid argument")
        assert command("echo '&'").startswith("'&'\n")
        assert command("python -c print('a & b', 1 & 3)").startswith("a & b 1\n")
        assert command("python -c x=1 & 3; print(x)").startswith("1\n")
        assert command("echo internal & literal").startswith("internal & literal\n")
        for target in (0, 1, 2):
            contains(command(f"kill {target}"), "permission")
        job, pids = launch("python -c while True: pass")
        assert len(pids) == 1
        contains(command("jobs"), f"[{job}] running {pids[0]}")
        assert command("echo shell-keeps-input").startswith("shell-keeps-input\n")
        command(f"kill %{job}")
        completed(job, 137)
        contains(command(f"fg %{job}"), "no child process")
        # Console readers cannot steal shell input while running in background.
        readers = [launch("cat") for _ in range(4)]
        contains(command("cat &"), "input too large")
        assert command("echo ownership").startswith("ownership\n")
        for reader, _ in readers:
            command(f"kill %{reader}")
            completed(reader, 137)
        assert free_pages(command("mem")) == baseline
        # All stages are tracked and cancelled, not just the last child.
        job, pids = launch("python -c while True: pass | cat | cat")
        assert len(pids) == 3
        command(f"kill %{job}")
        completed(job, 137)
        assert free_pages(command("mem")) == baseline
        # Native PID cancellation remains available, alongside whole-job IDs.
        job, pids = launch("cat")
        command(f"kill {pids[0]}")
        completed(job, 137)
        # A failed downstream spawn cancels/reaps a blocked console reader too.
        contains(command("cat | missing &"), "not found")
        contains(command("python -c while True: pass | missing"), "not found")
        assert free_pages(command("mem")) == baseline
        # Promote a real console waiter; it consumes input only after transfer.
        job, _ = launch("python -c import sys; print('waiting'); print(sys.stdin.read(1))")
        drain()
        guest.process.stdin.write(f"fg %{job}\r".encode())
        guest.process.stdin.flush()
        guest.until(f"fg %{job}")
        guest.process.stdin.write(b"Z")
        guest.process.stdin.flush()
        contains(guest.until("minik> "), "Z\n")
        contains(command("jobs"), f"[{job}] done 0 ")
        # Foreground programs still receive console input after ownership opt-in.
        foreground = "python -c import sys; print('input-ready'); print(sys.stdin.read(1))"
        guest.process.stdin.write(foreground.encode() + b"\r")
        guest.process.stdin.flush()
        guest.until(foreground)
        guest.until("input-ready")
        guest.process.stdin.write(b"Y")
        guest.process.stdin.flush()
        contains(guest.until("minik> "), "Y\n")
        assert command("cd /tmp").startswith("minik> ")
        command("echo file > input")
        job, _ = launch("cat < input | wc -c > result")
        completed(job, 0)
        assert command("cat result").startswith("5 -\n")
        command(
            "python -c open('script','w').write("
            "'set MSG=scriptstate\\necho ${MSG} | wc -c > source-result')"
        )
        command("source script")
        assert command("cat source-result").startswith("12 -\n")
        command("echo jobs-history")
        assert command("\x1b[A").startswith("jobs-history\n")
        assert command(
            "echo eight | cat | cat | cat | cat | cat | cat | wc -c"
        ).startswith("6 -\n")
        contains(command(
            "echo ninth | cat | cat | cat | cat | cat | cat | cat | wc"
        ), "input too large")
        assert command(
            "echo cap > input > input > input > input"
        ).startswith("minik> ")
        contains(command(
            "echo cap > input > input > input > input > input"
        ), "input too large")
        job, _ = launch("python -c import sys; sys.exit(7)")
        completed(job, 7)
        start = len(guest.transcript)
        job, pids = launch(
            "python -c import sys; sys.exit(7) | cat | cat | cat | cat | cat | cat | wc -c > result"
        )
        assert len(pids) == 8
        completed(job, 0)
        assert b"sh: exit status 7" in guest.transcript[start:]
        assert command("cat result").startswith("0 -\n")
        for _ in range(12):
            job, _ = launch("cat")
            command(f"kill %{job}")
            completed(job, 137)
        assert free_pages(command("mem")) == baseline
        # exit cancels/reaps outstanding children before init restarts the shell.
        launch("python -c while True: pass | cat")
        drain()
        guest.process.stdin.write(b"exit\r")
        guest.process.stdin.flush()
        guest.until("Minik shell.")
        guest.until("minik> ")
        assert free_pages(command("mem")) == baseline
        assert command("echo restarted").startswith("restarted\n")
        guest.halt()
        print(f"PASS shell jobs: CPUs={cpus}, 128 MiB, bounded jobs/all-stage reaping, "
              "console ownership/fg, native cancellation, partial failure, exit cleanup")
    except Exception:
        sys.stderr.write(guest.transcript.decode(errors="replace")[-24000:])
        raise
    finally:
        guest.close()


if __name__ == "__main__":
    for cpus in (1, 2, 4):
        exercise(cpus)
