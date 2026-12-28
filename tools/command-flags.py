#!/usr/bin/env python3
"""Verify built-in command options on disposable native 128 MiB guests."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import runpy
import tempfile

from smoke import Minik, ROOT, USER_ELFS, contains, free_pages


FIXTURES = {
    "/data/listing/z": b"zz\n",
    "/data/listing/a": b"aaa\n",
    "/data/listing/b": b"bb\n",
    "/data/listing/.hidden": b"h\n",
    "/data/listing/-dash": b"x\n",
    "/data/space name": b"\nAlpha one\n\n\nbeta TWO\n-x\nlast",
    "/data/lines": b"\nAlpha one\n\n\nbeta TWO\n-x\nlast",
    "/data/boundary": b"a" * 4095 + b"\n\n\nb\n",
    "/data/oversized": b"x" * 4096 + b"\n",
    "/data/early-error": b"match\n" + b"x" * 4096 + b"\n",
    "/data/kib": b"x" * 1536,
    "/data/empty": b"",
}


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def run(iso, output, cpus):
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="command-flags-", dir=ROOT / "build") as directory:
        root = Path(directory)
        source, disk = root / "blank.img", root / "fixtures.img"
        runpy.run_path(str(ROOT / "tools/disk-image.py"))["provision"](source, version=4)
        formatter = Minik(network=False, cpus=cpus, disk=source, iso=iso)
        try:
            contains(formatter.until("minik> ", timeout=120), "/data mounted (v4")
            formatter.halt()
        finally:
            formatter.close()
        additions = []
        for index, (destination, data) in enumerate(FIXTURES.items()):
            fixture = root / f"fixture-{index}"
            fixture.write_bytes(data)
            additions.append(f"{destination}={fixture}")
        runpy.run_path(str(ROOT / "tools/upgrade-image.py"))["upgrade"](
            source, disk, version=4, additions=additions)
        guest = Minik(network=False, cpus=cpus, disk=disk, iso=iso)
        checks = []
        status_reports = []
        try:
            contains(guest.until("minik> ", timeout=120), "/data mounted (v4")
            baseline = free_pages(guest.command("mem"))

            def check(command, expected="", status=0):
                result = guest.command(command, timeout=60)
                reports = re.findall(r"^sh: exit status (\d+)\n", result, re.M)
                assert (bool(reports) == bool(status)
                        and all(int(code) == status for code in reports)), (command, result)
                if reports:
                    status_reports.append(dict(command=command, status=status, reports=len(reports)))
                body = re.sub(r"^sh: exit status \d+\n", "", result, flags=re.M)
                assert body == expected + "minik> ", (command, result, expected)
                assert free_pages(guest.command("mem")) == baseline, command
                checks.append(command)

            def error(command, diagnostic, status):
                result = guest.command(command, timeout=60)
                contains(result, diagnostic)
                reports = re.findall(r"^sh: exit status (\d+)\n", result, re.M)
                assert reports and all(int(code) == status for code in reports), (command, result)
                status_reports.append(dict(command=command, status=status, reports=len(reports)))
                assert free_pages(guest.command("mem")) == baseline, command
                checks.append(command)

            # Deterministic sorting, ties/reverse, dot names, headings and real metadata.
            check("ls /data/listing", "-dash  2\na  4\nb  3\nz  3\n")
            check("ls -ar /data/listing", "z  3\nb  3\na  4\n.hidden  2\n-dash  2\n")
            check("ls -S /data/listing", "a  4\nb  3\nz  3\n-dash  2\n")
            check("ls -Sr /data/listing", "-dash  2\nz  3\nb  3\na  4\n")
            check('ls "/data/space name"', f"/data/space name  {len(FIXTURES['/data/space name'])}\n")
            check("mkdir /data/emptydir")
            check("ls /data/listing/a /data/emptydir", "/data/listing/a  4\n/data/emptydir:\n")
            check("ls /data/emptydir /data/listing/b", "/data/emptydir:\n/data/listing/b  3\n")
            check("ls -h /data/kib", "/data/kib  1.5KiB\n")
            check("touch /tmp/metadata")
            check("control chmod 640 /tmp/metadata")
            check("control chown 123 456 /tmp/metadata")
            check("ls -l /tmp/metadata", "- 0640 123 456 0 /tmp/metadata\n")
            stat = guest.command("control stat /data/listing/a")
            fields = re.search(r"kind=(\d+) size=(\d+) uid=(\d+) gid=(\d+) mode=([0-7]+)", stat)
            assert fields, stat
            kind, size, uid, gid, mode = fields.groups()
            check("ls -lah /data/listing/a",
                  f"{'d' if kind == '1' else '-'} {int(mode, 8):04o} {uid} {gid} {size}B /data/listing/a\n")
            listing = guest.command("ls -lah /data/listing")
            names = [line.split(" ", 5)[-1] for line in listing.splitlines()[:-1]]
            assert names == ["-dash", ".hidden", "a", "b", "z"], listing
            assert free_pages(guest.command("mem")) == baseline
            checks.append("ls -lah /data/listing")
            check("ls /data/absent /data/listing/a 2> /data/error", "/data/listing/a  4\n", 1)

            # Keep raw streaming/unterminated final lines and state across short/chunked reads.
            text = FIXTURES["/data/space name"].decode()
            check('cat "/data/space name"', text)
            check('cat -n "/data/space name"',
                  "     1\t\n     2\tAlpha one\n     3\t\n     4\t\n"
                  "     5\tbeta TWO\n     6\t-x\n     7\tlast")
            numbered = "\n     1\tAlpha one\n\n     2\tbeta TWO\n     3\t-x\n     4\tlast"
            check('cat -nbs "/data/space name"', numbered)
            check("cat -bn -s < /data/lines", numbered)
            check('cat -s "/data/space name" > /data/output')
            check("cat /data/output", "\nAlpha one\n\nbeta TWO\n-x\nlast")
            check("cat -nbs /data/boundary | wc -c", "4113 -\n")
            check("echo hello | cat -n", "     1\thello\n")
            check("cat /data/empty")
            check("cat /data/oversized | wc -c", "4097 -\n")

            # Literal patterns/OR/inversion, empty matches, exact statuses and quiet early exit.
            check('grep -nic -e "alpha one" -e TWO "/data/space name"', "2\n")
            check('grep -vc -e "Alpha one" -e TWO "/data/space name"', "5\n")
            check('grep -n -e "-x" "/data/space name"', "6:-x\n")
            check('grep -- "-x" "/data/space name"', "-x\n")
            check('grep -e "Alpha one" "/data/space name"', "Alpha one\n")
            check('grep -eTWO "/data/space name"', "beta TWO\n")
            check('grep -c -e "" "/data/space name"', "7\n")
            check('grep -c absent "/data/space name"', "0\n", 1)
            check("grep -c -e '' /data/empty", "0\n", 1)
            check("grep -q -e '' /data/empty", status=1)
            check('grep -ncq -e "-x" < /data/lines')
            check('grep -q absent "/data/space name"', status=1)
            check("echo 'two words' | grep -c -e 'two words'", "1\n")
            check("grep -c -e $ /data/listing/a", "0\n", 1)
            check('grep -n last "/data/space name"', "7:last\n")
            check("grep -cq x /data/boundary", status=1)
            error("grep x /data/oversized", "input too large", 2)
            check("grep -ncq match /data/early-error")
            error("grep -c match /data/early-error", "input too large", 2)
            check("cat /data/listing/a /data/listing/b 2> /data/error", status=2)
            check("grep -q a /data/boundary", "")
            check("grep -q a /data/boundary > /data/output")
            check("cat /data/output")
            for command, status in (("grep -q a /data/boundary", 0),
                                    ("grep -q absent /data/boundary", 1),
                                    ("grep a /data/missing", 2)):
                result = guest.command("control profile light " + command)
                contains(result, f"profile: wait kind=0 status={status} detail=0")
                assert free_pages(guest.command("mem")) == baseline
                checks.append("native wait: " + command)

            # Native cwd/dash operands, existing parent semantics and explicit VFS failures.
            check("cd /data/listing")
            check("ls -- -dash", "-dash  2\n")
            check("cat -- -dash", "x\n")
            check("grep -e x -- -dash", "x\n")
            check("mkdir -p -- '-parent space/child'")
            check("mkdir -p -- '-parent space/child'")
            check("ls -- '-parent space'", "child/  0\n")
            check("cd /")
            check("mkdir -p '/data/tree/branch/leaf' /data/tree/branch/../sibling")
            check("mkdir -p /data/tree/branch/leaf")
            check("ls /data/tree", "branch/  0\nsibling/  0\n")
            error("mkdir /data/tree", "already exists", 1)
            error("mkdir -p /data/listing/a", "not a directory", 1)
            error("mkdir -p /data/listing/a/../escape", "not a directory", 1)
            error("mkdir /data/no-parent/child", "not found", 1)
            error("cat /data/listing", "is a directory", 1)
            error("grep a /data/listing", "is a directory", 2)
            error("ls /data/no-such-entry", "not found", 1)
            error("cat /data/no-such-entry", "not found", 1)
            error("grep a /data/no-such-entry", "not found", 2)
            error("mkdir -p /data/" + "x" * 48, "input too large", 1)
            for name in ("ls", "cat", "grep", "mkdir"):
                result = guest.command(f"{name} --help")
                contains(result, f"usage: {name} ")
                assert "sh: exit status" not in result, result
                error(f"{name} -Z", "usage:", 2)
                error(f"{name} --not-an-option", "usage:", 2)
            error("grep -e", "usage:", 2)
            error("grep", "usage:", 2)
            error("mkdir", "usage:", 2)
            error("mkdir ''", "invalid argument", 1)
            # Physical console Ctrl-D remains genuine EOF, not an empty-input substitution.
            check("terminal cooked")
            guest.process.stdin.write(b"cat -n\r")
            guest.process.stdin.flush()
            guest.until("cat -n")
            guest.until("\n")
            guest.process.stdin.write(b"console-line\n\x04")
            guest.process.stdin.flush()
            contains(guest.until("minik> ", timeout=60), "     1\tconsole-line\n")
            assert free_pages(guest.command("mem")) == baseline
            check("terminal raw")
            checks.append("cat -n physical cooked stdin/Ctrl-D")
            guest.halt()
            stacks = [
                dict(cpu=int(cpu), used=int(used), budget=int(budget), margin=int(margin))
                for cpu, used, budget, margin in re.findall(
                    rb"smp: CPU (\d+) dispatch stack used=(\d+) budget=(\d+) margin=(\d+)",
                    guest.transcript)
            ]
            assert len(stacks) == cpus, stacks
            assert all(s["budget"] == 65536 and s["margin"] >= 8192
                       and s["used"] + s["margin"] == 65536 for s in stacks), stacks
            (output / f"evidence-{cpus}.json").write_text(json.dumps({
                "cpus": cpus, "memory_mib": 128, "iso_sha256": digest(iso),
                "commands": checks, "exact_frame_recovery_after_commands": True,
                "nonzero_status_reports": status_reports,
                "dispatch_stacks": stacks,
                "binary_sha256": {name: digest(USER_ELFS / name)
                                  for name in ("ls", "cat", "grep", "mkdir", "help")},
            }, indent=2) + "\n")
        except Exception:
            print(guest.transcript.decode(errors="replace")[-14000:])
            raise
        finally:
            (output / f"guest-{cpus}.log").write_bytes(guest.transcript)
            guest.close()
    print(f"PASS command flags: {cpus} CPUs, 128 MiB, {len(checks)} exact checks, "
          f"frame recovery, stack margin >= {min(s['margin'] for s in stacks)}", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", type=Path, default=ROOT / "build/minik.iso")
    parser.add_argument("--output", type=Path, default=ROOT / "build/command-flags")
    parser.add_argument("--cpus", type=int, nargs="+", choices=(2, 4), default=(2, 4))
    args = parser.parse_args()
    for cpus in args.cpus:
        run(args.iso.resolve(), args.output.resolve(), cpus)
