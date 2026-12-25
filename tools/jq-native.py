#!/usr/bin/env python3
"""Real upstream jq acceptance on private MinikFSv4 disks, never a Linux proxy."""
import argparse
import hashlib
import json
import re
from pathlib import Path
import runpy
import shlex
import tempfile

from smoke import Minik, ROOT, contains, free_pages

image_tools = runpy.run_path(str(ROOT / "tools/upgrade-image.py"))
provision = runpy.run_path(str(ROOT / "tools/disk-image.py"))["provision"]


def command(guest, *args):
    return guest.command(" ".join(shlex.quote(str(arg)) for arg in args), timeout=120)


def result(guest, expected, *args):
    output = command(guest, "/data/jq", "-M", *args)
    assert output == expected + "\nminik> ", output


def failure(guest, status, text, *args):
    output = command(guest, "/data/jq", "-M", *args)
    contains(output, text)
    contains(output, f"sh: exit status {status}\n")


def run(cpus, iso):
    (ROOT / f"build/ports-jq/native-results-{cpus}.json").unlink(missing_ok=True)
    artifact = ROOT / "build/ports-jq/jq"
    profile = ROOT / "build/ports-jq/profile/jq"
    measurement = json.loads((ROOT / "build/ports-jq/measurement.json").read_text())
    profile_measurement = json.loads((ROOT / "build/ports-jq/profile/measurement.json").read_text())
    assert hashlib.sha256(artifact.read_bytes()).hexdigest() == measurement["artifact_sha256"]
    assert hashlib.sha256(profile.read_bytes()).hexdigest() == profile_measurement["artifact_sha256"]
    evidence = dict(cpus=cpus, guest_mib=128,
                    artifact_sha256=measurement["artifact_sha256"],
                    artifact_bytes=artifact.stat().st_size,
                    elf_loaded_pages=measurement["elf_loaded_pages"],
                    profile_artifact_sha256=profile_measurement["artifact_sha256"],
                    profile_elf_loaded_pages=profile_measurement["elf_loaded_pages"],
                    harness_sha256=hashlib.sha256(Path(__file__).read_bytes()).hexdigest())
    if artifact.stat().st_size > 2097152 or measurement["elf_loaded_pages"] >= 512:
        raise ValueError("jq exceeds unchanged native disk/process budget")
    with tempfile.TemporaryDirectory(prefix=f"jq-native-{cpus}-",
                                     dir=ROOT / "build/ports-jq") as directory:
        work = Path(directory)
        blank = work / "blank.img"
        provision(blank, version=4)
        guest = Minik(cpus=cpus, network=False, disk=blank, iso=iso)
        try:
            contains(guest.until("minik> ", timeout=90), "/data mounted (v4")
            guest.halt()
        finally:
            guest.close()
        fixtures = {
            "input.json": '[{"x":1},{"x":2},{"x":3}]\n',
            "filter.jq": "reduce .[] as $v (0; . + $v.x)\n",
            "bad.json": '{"broken":}\n',
            "bad.jq": ". | (\n",
        }
        additions = [f"/data/jq={artifact}", f"/data/jq-profile={profile}"]
        for name, content in fixtures.items():
            path = work / name
            path.write_text(content)
            additions.append(f"/data/{name}={path}")
        disk = work / "jq.img"
        image_tools["upgrade"](blank, disk, version=4, additions=additions)
        guest = Minik(cpus=cpus, network=False, disk=disk, iso=iso)
        try:
            guest.until("minik> ", timeout=90)
            baseline = free_pages(guest.command("mem"))
            result(guest, "jq-1.8.2", "--version")
            contains(command(guest, "/data/jq", "-nc", "6"),
                     "\x1b[0;39m6\x1b[0m\n")
            result(guest, "6", "-c", "-f", "/data/filter.jq", "/data/input.json")
            result(guest, '{"a":[0,1,4,9],"b":"a b"}',
                   "-nc", "--arg", "word", "a b",
                   "{a:[range(0;4)|.*.],b:$word}")
            result(guest, '{"x":7}', "-nc", "--argjson", "x", "7", "{x:$x}")
            result(guest, '""', "-nc", "--arg", "word", "", "$word")
            guest.command("export JQ_NATIVE=real")
            result(guest, '"real"', "-nc", "$ENV.JQ_NATIVE")
            result(guest, "true", "-nc", r'"\u00e9\u00e9"|test("^(.)\\1$")')
            result(guest, '{"x":"é","y":"a"}', "-nc",
                   r'"\u00e9a"|capture("(?<x>\u00e9)(?<y>a)")')
            result(guest, "2", "-nc",
                   r'"\u03b1\u03b2"|match("(?<x>\\p{Greek}+)")|.captures[0].length')
            result(guest, "0.30000000000000004", "-nc", "0.1+0.2")
            result(guest, "3.0000000000000004", "-nc", "pow(9.000000000000002;0.5)")
            result(guest, "123456789012345678901234567890", "-nc",
                   "123456789012345678901234567890")
            result(guest, "-2", "-nc", "--", "-1.3|floor")
            failure(guest, 1, "false", "-nec", "false")
            failure(guest, 4, "sh: exit status 4", "-nec", "empty")
            failure(guest, 7, "sh: exit status 7", "-nc", "halt_error(7)")
            contains(guest.command(
                "cat /data/input.json | /data/jq -Mc 'map(.x)|add'"), "6\n")
            contains(guest.command(
                "/data/jq -c 'map(.x)' < /data/input.json > /data/jq-result"), "minik> ")
            contains(guest.command("cat /data/jq-result"), "[1,2,3]\n")
            failure(guest, 5, "parse error", "-c", ".", "/data/bad.json")
            failure(guest, 3, "compile error", "-cf", "/data/bad.jq", "/data/input.json")
            failure(guest, 2, "Could not open file", "-c", ".", "/data/missing")
            result(guest, "true", "-nc", "now>1700000000 and now<4102444800")
            result(guest, "[1970,0,1,0,0,0,4,0]", "-nc", "0|gmtime")
            samples = []
            for filter, expected in [("1", "1"), ("[range(0;1000)]|length", "1000"),
                                     (r'"\u00e9\u00e9"|test("^(.)\\1$")', "true")]:
                output = command(guest, "/data/jq-profile", "-Mnc", filter)
                assert output.startswith(expected + "\n"), output
                match = re.search(r"MINIK-JQ-MEMORY pages=(\d+) live=(\d+) peak=(\d+)", output)
                assert match, output
                assert int(match[1]) <= 384 and int(match[3]) >= int(match[2]), output
                samples.append(dict(filter=filter, heap_pages=int(match[1]),
                                    live_bytes=int(match[2]), peak_bytes=int(match[3])))
            (ROOT / f"build/ports-jq/allocations-{cpus}.json").write_text(
                json.dumps(dict(**evidence, native_heap_samples=samples), indent=2) + "\n")
            # A real upstream allocation failure, followed by exact process-frame recovery.
            oom = command(guest, "/data/jq", "-nc", "[range(0;1000000)]|length")
            assert "cannot allocate memory" in oom or "out of memory" in oom, oom
            assert free_pages(guest.command("mem")) == baseline
            for _ in range(3):
                result(guest, "6", "-c", "-f", "/data/filter.jq", "/data/input.json")
                assert free_pages(guest.command("mem")) == baseline
            guest.halt()
        finally:
            (ROOT / f"build/ports-jq/native-{cpus}.log").write_bytes(guest.transcript)
            guest.close()
        committed = disk.read_bytes()
        image_tools["validate_image"](committed)
        guest = Minik(cpus=cpus, network=False, disk=disk, iso=iso,
                      disk_options=",readonly=on")
        try:
            guest.until("minik> ", timeout=90)
            contains(guest.command("cat /data/jq-result"), "[1,2,3]\n")
            result(guest, "6", "-c", "-f", "/data/filter.jq", "/data/input.json")
            guest.halt()
        finally:
            (ROOT / f"build/ports-jq/native-ro-{cpus}.log").write_bytes(guest.transcript)
            guest.close()
        assert disk.read_bytes() == committed, "read-only jq guest changed private disk"
    (ROOT / f"build/ports-jq/native-results-{cpus}.json").write_text(
        json.dumps(dict(**evidence, native_heap_samples=samples, result="PASS",
                        checks=["upstream TTY colors", "argv and environment",
                                "stdin/files/reduce/objects/pipelines", "Unicode Oniguruma",
                                "binary64 adjacent pow and exact decimal",
                                "exit statuses and malformed inputs", "native UTC clock",
                                "bounded OOM and exact frame recovery",
                                "v4 durable output and unchanged readonly reboot"]),
                   indent=2) + "\n")
    print(f"PASS native upstream jq: CPUs={cpus},128MiB,Unicode Onig,decNumber,"
          "stdin/files/pipeline/argv/errors/OOM,v4 durable output")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cpus", nargs="+", type=int, choices=(1, 2, 4), default=[1])
    parser.add_argument("--iso", type=Path, required=True)
    parser.add_argument("--foundations-ready", action="store_true",
                        help="explicit coordinator readiness for merged libc/shell/FPU")
    args = parser.parse_args()
    if not args.foundations_ready:
        parser.error("native guests deferred until merged libc/shell/FPU readiness")
    for cpus in args.cpus:
        run(cpus, args.iso)


if __name__ == "__main__":
    main()
