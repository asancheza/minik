#!/usr/bin/env python3
"""Run genuine disk-only basic commands in an isolated 128 MiB Minik guest."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import runpy
import tempfile

from smoke import Minik, ROOT, contains, free_pages

disk_tools = runpy.run_path(str(ROOT / "tools/disk-image.py"))
image_tools = runpy.run_path(str(ROOT / "tools/upgrade-image.py"))
NAMES = ("cut", "tr", "uniq", "tee", "xargs", "printf", "env", "which", "date", "du", "df")


def run(iso, output, cpus):
    output.mkdir(parents=True, exist_ok=True)
    binaries = {name: ROOT / "build/basic/stripped" / name for name in NAMES}
    with tempfile.TemporaryDirectory(prefix="basic-guest-", dir=ROOT / "build") as directory:
        root = Path(directory)
        source, disk = root / "source.img", root / "basic.img"
        disk_tools["provision"](source, version=4)
        guest = Minik(network=False, cpus=cpus, disk=source, iso=iso)
        try:
            contains(guest.until("minik> ", timeout=120), "/data mounted (v4")
            guest.halt()
        finally:
            guest.close()
        fixtures = {
            "records": b"alpha=2\nbeta=3\n\xc3\xa9clair=4\n",
            "duplicates": b"a\na\nb\n",
            "words": b"'one two' three four\n",
        }
        additions = [f"/data/bin/{name}={binary}" for name, binary in binaries.items()]
        for name, data in fixtures.items():
            fixture = root / name
            fixture.write_bytes(data)
            additions.append(f"/data/{name}={fixture}")
        image_tools["upgrade"](source, disk, version=4, additions=additions)
        guest = Minik(network=False, cpus=cpus, disk=disk, iso=iso)
        passed = []
        try:
            contains(guest.until("minik> ", timeout=120), "/data mounted (v4")

            def check(name, command, expected):
                baseline = free_pages(guest.command("mem"))
                result = guest.command(command, timeout=90)
                assert result == expected + "minik> ", (command, result)
                assert free_pages(guest.command("mem")) == baseline, name
                passed.append(name)
                print(f"PASS native {name}: exact output and frame recovery", flush=True)

            check("cut", "/data/bin/cut -d = -f 2 /data/records", "2\n3\n4\n")
            check("tr", "cat /data/records | /data/bin/tr a-z A-Z",
                  "ALPHA=2\nBETA=3\n\u00e9CLAIR=4\n")
            check("uniq", "/data/bin/uniq /data/duplicates", "a\nb\n")
            text = fixtures["records"].decode()
            check("tee", "cat /data/records | /data/bin/tee /data/copied", text)
            check("tee-file", "/data/bin/cut -b 1- /data/copied", text)
            check("xargs", r"/data/bin/xargs -n 2 /data/bin/printf '%s\n' < /data/words",
                  "one two\nthree\nfour\n")
            check("printf", r"/data/bin/printf '%08x:%s:%.2f\n' 42 done 1.25",
                  "0000002a:done:1.25\n")
            check("env", "/data/bin/env -i NATIVE=present /data/bin/env", "NATIVE=present\n")
            assert guest.command("export PATH=/bin:/data/bin") == "minik> "
            check("which", "/data/bin/which cut", "/data/bin/cut\n")
            check("date", "/data/bin/date -d 0 +%F_%T_%Z", "1970-01-01_00:00:00_UTC\n")
            check("du", "/data/bin/du -s /data/records",
                  f"{len(fixtures['records'])} logical-bytes\t/data/records\n")
            baseline = free_pages(guest.command("mem"))
            result = guest.command("/data/bin/df")
            assert "sh: exit status" not in result, result
            fields = {name: int(value) for name, value in re.findall(r"(\w+)=(\d+)", result)}
            assert fields["mounted"] == 1 and fields["readonly"] == 0 and fields["error"] == 0, result
            assert fields["sectors"] == disk.stat().st_size // 512, result
            assert fields["available_node_slots"] == fields["total_nodes"] - fields["used_nodes"], result
            assert fields["file_capacity"] >= len(fixtures["records"]), result
            assert free_pages(guest.command("mem")) == baseline, "df"
            passed.append("df")
            print("PASS native df: actual disk geometry/node fields and frame recovery", flush=True)
            baseline = free_pages(guest.command("mem"))
            result = guest.command("/data/bin/cut -f 0 /data/records")
            contains(result, "sh: exit status 1")
            result = guest.command("/data/bin/xargs /data/missing-command < /data/words")
            contains(result, "sh: exit status 127")
            contains(result, "No such file or directory")
            assert free_pages(guest.command("mem")) == baseline, "error paths"
            contains(guest.command("echo basic-guest-shell-ok"), "basic-guest-shell-ok\n")
            guest.halt()
            (output / f"evidence-{cpus}.json").write_text(json.dumps({
                "cpus": cpus, "memory_mib": 128, "network": False,
                "iso_sha256": hashlib.sha256(iso.read_bytes()).hexdigest(),
                "passed": passed, "storage": fields,
                "binary_sha256": {name: hashlib.sha256(binary.read_bytes()).hexdigest()
                                  for name, binary in binaries.items()},
                "qualification": "Native smoke tests, not complete compatibility or quota certification.",
            }, indent=2) + "\n")
        except Exception:
            print(guest.transcript.decode(errors="replace")[-12000:])
            raise
        finally:
            (output / f"guest-{cpus}.log").write_bytes(guest.transcript)
            guest.close()
    print(f"PASS eleven native basic tools: {cpus} CPUs, 128 MiB", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--cpus", type=int, choices=(2, 4), default=2)
    args = parser.parse_args()
    run(args.iso, args.output, args.cpus)
