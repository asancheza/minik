#!/usr/bin/env python3
"""Run the pinned original core's self/holder lifecycle in private native guests."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import runpy
import shutil
import tempfile
import time

from smoke import Minik, ROOT, contains, free_pages


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def cli(guest, arguments):
    command = "control profile large /data/herdr-core --json " + arguments
    guest.process.stdin.write(command.encode() + b"\r")
    guest.process.stdin.flush()
    # The original JSON screen can contain an escaped "\nminik> " prompt.
    output = guest.until("\nminik> ", timeout=120).split("\n", 1)[1]
    contains(output, "profile: wait kind=0 status=0 detail=0")
    records = [json.loads(line) for line in output.splitlines()
               if line.startswith("{") and line.endswith("}")]
    if len(records) != 1 or not isinstance(records[0], dict) or "error" in records[0]:
        raise AssertionError(f"expected one successful original CLI response:\n{output}")
    return records[0]


def parentage(guest, pid, parent):
    output = guest.command("ps")
    records = [line.split() for line in output.splitlines()
               if re.match(r"^\d+ \d+ ", line)]
    found = [record for record in records if int(record[0]) == pid]
    assert len(found) == 1 and int(found[0][1]) == parent, output
    assert any(record[0] == "1" and record[-1] == "init" for record in records), output


def reclaimed(guest, baseline):
    for _ in range(100):
        output = guest.command("mem")
        match = re.search(r"pages: total=(\d+) free=(\d+) processes=(\d+)", output)
        if match is None:
            raise AssertionError(f"missing native memory census:\n{output}")
        if int(match[2]) == baseline and int(match[3]) == 3:
            return
        time.sleep(0.02)
    raise AssertionError(
        f"original core/holder did not reclaim {baseline} free pages:\n{output}\n{guest.command('ps')}")


def run(source, iso, identity, cpus, cycles, contents):
    log = ROOT / f"build/herdr-self-native-{cpus}.log"
    with tempfile.TemporaryDirectory(prefix=f"herdr-self-{cpus}-", dir=ROOT / "build") as directory:
        disk = Path(directory) / "private.img"
        shutil.copyfile(source, disk)
        guest = Minik(cpus=cpus, network=False, disk=disk, iso=iso)
        try:
            contains(guest.until("minik> ", timeout=120), "/data mounted (v5")
            for command in ["mkdir /data/h", "mkdir /tmp/hr", "export HOME=/data/h",
                            "export XDG_RUNTIME_DIR=/tmp/hr", "cd /data/h"]:
                output = guest.command(command)
                assert "sh: exit status" not in output, output
            contains(guest.command("pwd"), "/data/h")
            baseline = free_pages(guest.command("mem"))
            observations = []
            for cycle in range(cycles):
                started = cli(guest, "server start")
                pid = started["pid"]
                assert isinstance(pid, int) and pid > 0, started
                assert started["version"] == "0.1.23", started
                parentage(guest, pid, 1)
                assert cli(guest, "server status")["pid"] == pid
                terminal = cli(guest, f"run --bg --name native-{cycle} sh")
                address = terminal["address"]
                assert isinstance(address, str) and address, terminal
                status = cli(guest, "server status")
                holder = status["holder"]
                assert holder and holder["current"] and holder["terminals"] == 1, status
                parentage(guest, holder["pid"], pid)
                # Original takeover validates the holder's build against its own
                # genuine303 identity; PID/argv are not an executable-hash oracle.
                # Original server.stop intentionally terminates holders/programs.
                # Abrupt native PID cancellation tests actual crash reattachment.
                cancelled = guest.command(f"kill {pid}")
                assert "sh: exit status" not in cancelled, cancelled
                parentage(guest, holder["pid"], 1)
                restarted = cli(guest, "server start")
                assert restarted["pid"] != pid, restarted
                assert restarted["core"]["id"] == started["core"]["id"], restarted
                adopted = cli(guest, "server status")
                assert any(item["pid"] == holder["pid"] and item["current"]
                           for item in adopted["holders"]), adopted
                cli(guest, f'send {address} "pwd"')
                for _ in range(50):
                    text = cli(guest, f"read {address}")
                    if "/data/h" in json.dumps(text):
                        break
                    time.sleep(0.02)
                else:
                    raise AssertionError(f"original live PTY produced no cwd output: {text}")
                cli(guest, f'send {address} "exit"')
                finished = cli(guest, f"wait {address} --timeout 5")
                assert finished["ended"] and finished["exit_code"] == 0, finished
                cli(guest, f"rm {address}")
                # Native interactive sh exits zero; its real -c mode supports a
                # selected exit status without changing the shell for this port.
                status_terminal = cli(guest, f'run --bg --name status-{cycle} sh -c "exit 7"')
                status_address = status_terminal["address"]
                status_exit = cli(guest, f"wait {status_address} --timeout 5")
                assert status_exit["ended"] and status_exit["exit_code"] == 7, status_exit
                cli(guest, f"rm {status_address}")
                stopped = cli(guest, "server stop")
                assert stopped["stopped"] is True, stopped
                reclaimed(guest, baseline)
                observations.append({"core_pid": pid, "reconnected_core_pid": restarted["pid"],
                                     "holder_pid": holder["pid"], "terminal": address,
                                     "typed_program_exits": [0, 7], "free_pages": baseline})
            guest.halt()
            for name, expected in identity["files"].items():
                data = contents(disk, "/data/" + name)
                assert len(data) == expected["bytes"]
                assert hashlib.sha256(data).hexdigest() == expected["sha256"]
            return {"cpus": cpus, "guest_mib": 128, "cycles": observations}
        except Exception:
            for name in ("core.log", "holder.log"):
                diagnostic = guest.command(
                    f"cat /data/h/.local/state/herdr-core/default/{name}", timeout=30)
                (ROOT / f"build/herdr-self-native-{cpus}-{name}").write_text(diagnostic)
            print(guest.transcript.decode(errors="replace")[-24000:])
            raise
        finally:
            log.write_bytes(guest.transcript)
            guest.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", type=Path, required=True)
    parser.add_argument("--disk", type=Path, required=True)
    parser.add_argument("--identity", type=Path, required=True)
    parser.add_argument("--cpus", nargs="+", type=int, choices=(2, 4), default=[2, 4])
    parser.add_argument("--cycles", type=int, choices=(1, 2, 3), default=2)
    args = parser.parse_args()
    if args.disk.is_symlink() or not args.disk.is_file():
        raise ValueError("source must be a stopped private regular v5 image")
    identity = json.loads(args.identity.read_text())
    assert identity["core"] == "b7a5ad18f4c96ed49d1242d7aa43dc07abfde70e"
    assert set(identity["files"]) == {"herdr-core", "hc.notices"}
    assert identity["files"]["hc.notices"] == {
        "bytes": 4262989,
        "sha256": "9e51d404192b73c1806afeb0d31950b2036a6bfb8dacead1209b6c761e904103",
    }
    before = digest(args.disk)
    assert before == identity["disk_sha256"]
    contents = runpy.run_path(str(ROOT / "tools/filesystem-v5.py"))["contents"]
    for name, expected in identity["files"].items():
        data = contents(args.disk, "/data/" + name)
        assert len(data) == expected["bytes"]
        assert hashlib.sha256(data).hexdigest() == expected["sha256"]
    results = [run(args.disk, args.iso, identity, cpu, args.cycles, contents) for cpu in args.cpus]
    assert digest(args.disk) == before
    result = {"result": "PASS", "iso_sha256": digest(args.iso),
              "disk_sha256": before, "files": identity["files"], "native": results}
    (ROOT / "build/herdr-self-native-proof.json").write_text(json.dumps(result, indent=2) + "\n")
    print(json.dumps(result))


if __name__ == "__main__":
    main()
