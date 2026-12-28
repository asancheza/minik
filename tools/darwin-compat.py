#!/usr/bin/env python3
"""Verify an expanded Darwin subset using unchanged binaries from the local macOS host."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import runpy
import shlex
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
SOURCES = {
    "true": "/usr/bin/true", "false": "/usr/bin/false", "echo": "/bin/echo",
    "pwd": "/bin/pwd", "dirname": "/usr/bin/dirname", "basename": "/usr/bin/basename",
    "cat": "/bin/cat", "head": "/usr/bin/head",
}
CASES = {
    "true": [[]],
    "false": [[]],
    "echo": [["compat", "echo"], ["-n", "no-newline"]],
    "pwd": [[], ["-P"], ["-L"]],
    "dirname": [["/usr/local/bin/"], ["/"], [""], ["a/b/c"], ["a"]],
    "basename": [["/usr/local/bin/minik.txt", ".txt"], ["/"], [""],
                 ["-a", "/a/one", "/b/two"], ["-s", ".txt", "/a/file.txt"]],
    "cat": [["input"], ["-n", "input"], ["-b", "input"], ["-s", "input"],
            ["-e", "input"], ["-t", "input"], ["input", "input"], ["missing"]],
    "head": [["-n", "2", "input"], ["-c", "5", "input"],
             ["-n", "1", "input", "other"], ["missing"]],
}


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def guest(fixtures, prepare):
    import storage
    from darwin import existing
    from smoke import contains, free_pages

    fixtures = Path(fixtures)
    cpus = os.environ.get("CPUS", "2")
    storage.LOG = ROOT / f"build/darwin-compat-{cpus}.log"
    storage.LOG.write_bytes(b"")
    os.environ["MINIK_TEST_ISO"] = "build/darwin/minik.iso"
    provision = runpy.run_path(str(ROOT / "tools/disk-image.py"))["provision"]
    upgrade = runpy.run_path(str(ROOT / "tools/upgrade-image.py"))["upgrade"]
    programs = {path.name: path for path in fixtures.glob("mac-*")}
    target = ROOT / "build/darwin/macos-data.img"
    retained = prepare and os.path.lexists(target)
    if retained:
        for forbidden in (ROOT / "build/minik-data.img", ROOT / "build/darwin/minik-data.img"):
            if forbidden.exists() and target.samefile(forbidden):
                raise ValueError(f"{target}: aliases a protected Minik disk")
        existing(target, programs)
    expected = json.loads((fixtures / "expected.json").read_text())
    with tempfile.TemporaryDirectory(prefix="darwin-compat-", dir=ROOT / "build") as directory:
        directory = Path(directory)
        blank, disk = directory / "blank.img", directory / "commands.img"
        provision(blank)
        with storage.boot(blank) as (vm, _):
            vm.halt()
        additions = [f"/data/{path.name}={path}" for path in fixtures.iterdir()
                     if path.name != "expected.json"]
        upgrade(blank, disk, additions=additions)
        with storage.boot(disk) as (vm, _):
            assert vm.command("cd /data") == "minik> "
            baseline = free_pages(vm.command("mem"))
            for case in expected:
                for suffix in ("", "-x64"):
                    executable = f"/data/mac-{case['program']}{suffix}"
                    command = shlex.join([executable, *case["args"]])
                    vm.command(f"write /tmp/darwin-case {command}")
                    output = vm.command("source /tmp/darwin-case")
                    error = case["stderr"].replace(f"mac-{case['program']}:",
                                                  f"mac-{case['program']}{suffix}:", 1)
                    wanted = case["stdout"] + error
                    if case["status"]:
                        wanted += (f"sh: exit status {case['status']}\n"
                                   f"sh: /tmp/darwin-case:1: exit status {case['status']}\n")
                    assert output == wanted + "minik> ", (command, wanted, output)
            contains(vm.command("/data/darwin-abi"), "Darwin ABI: files/stat144")
            for index in range(10):
                assert vm.command(f"export DARWIN_PORT_{index}=value{index}") == "minik> "
            contains(vm.command("/data/darwin-abi environment"), "Darwin environment: extended vector OK")
            for index in range(10):
                assert vm.command(f"unset DARWIN_PORT_{index}") == "minik> "
            contains(vm.command("/data/darwin-abi stack-fail"), "stack protector check failed")
            for mode in ("readonly", "unmapped"):
                output = vm.command(f"/data/darwin-abi {mode}")
                contains(output, " fault 14 ")
                contains(output, "terminated")
                contains(output, "exit status 142")
            contains(vm.command("echo pipe-original | /data/mac-cat"), "pipe-original\n")
            contains(vm.command("/data/mac-cat input | /data/mac-head -n 1"), "alpha\n")
            assert vm.command("control chmod 600 /data/private") == "minik> "
            contains(vm.command("control run 1000 1000 0 /data/mac-cat /data/private"), "Permission denied")
            contains(vm.command("control run 1000 1000 0 /data/darwin-abi identity"),
                     "Darwin identity: 1000:1000 cwd=/data\n")
            contains(vm.command("control jail /data 1000 1000 0 /mac-pwd -P"), "/\n")
            contains(vm.command("control jail /data 1000 1000 0 /darwin-abi identity"),
                     "Darwin identity: 1000:1000 cwd=/\n")
            assert vm.command("/data/mac-cat input > /data/saved") == "minik> "
            assert vm.command("/data/mac-cat saved") == (fixtures / "input").read_text() + "minik> "
            assert free_pages(vm.command("mem")) == baseline, "Darwin compatibility leaked owned frames"
            contains(vm.command("/bin/echo native-still-works"), "native-still-works\n")
            vm.halt()
        with storage.boot(disk) as (vm, _):
            assert vm.command("/data/mac-cat /data/saved") == (fixtures / "input").read_text() + "minik> "
            vm.halt()
        if prepare and not retained:
            ready = directory / "ready.img"
            upgrade(blank, ready, additions=[f"/data/{name}={path}" for name, path in programs.items()])
            with storage.boot(ready) as (vm, _):
                assert vm.command("/data/mac-basename /apps/notes.txt .txt") == "notes\nminik> "
                vm.halt()
            os.link(ready, target)
        if prepare:
            print(f"{'Preserving' if retained else 'Prepared'} {target}")
    print("Darwin compatibility: original pwd/dirname/basename/cat/head, universal/thin, "
          "host output/status, ABI probe, pipes, permissions, jail, persistence and reclamation passed")


def host(prepare):
    if sys.platform != "darwin":
        raise SystemExit("Run on macOS: original Apple binaries are imported locally, never downloaded.")
    hashes = {}
    with tempfile.TemporaryDirectory(prefix="darwin-compat-") as directory:
        fixtures = Path(directory)
        for name, source in SOURCES.items():
            path = fixtures / f"mac-{name}"
            shutil.copyfile(source, path)
            hashes[name] = digest(path)
            assert hashes[name] == digest(Path(source))
            subprocess.run(["xcrun", "lipo", source, "-thin", "x86_64", "-output",
                            str(fixtures / f"mac-{name}-x64")], check=True)
        (fixtures / "input").write_text("alpha\n\n\nbeta\tz\nlast")
        (fixtures / "other").write_text("other-line\n")
        (fixtures / "private").write_text("root-only\n")
        expected = []
        for name, cases in CASES.items():
            for args in cases:
                output = subprocess.run([SOURCES[name], *args],
                                        cwd=fixtures, env={"LC_ALL": "C", "PATH": "/usr/bin:/bin"},
                                        capture_output=True, text=True)
                if output.returncode < 0:
                    raise ValueError(f"{SOURCES[name]} terminated by signal {-output.returncode}")
                error = output.stderr
                if error.startswith(name + ":"):
                    error = "mac-" + error
                expected.append({"program": name, "args": args, "status": output.returncode,
                                 "stdout": output.stdout.replace(str(fixtures.resolve()), "/data")
                                                        .replace(str(fixtures), "/data"),
                                 "stderr": error})
        subprocess.run(["xcrun", "clang", "-arch", "x86_64", "-O1", "-mno-red-zone",
                        "-mmacosx-version-min=13.0", "-fno-stack-protector", "-D_FORTIFY_SOURCE=0",
                        "-Wl,-fixup_chains", str(ROOT / "user/examples/darwin-abi.c"),
                        "-o", str(fixtures / "darwin-abi")], check=True)
        (fixtures / "expected.json").write_text(json.dumps(expected))
        subprocess.run(["docker", "run", "--rm", "--network", "none",
                        "-e", f"CPUS={os.environ.get('CPUS', '2')}",
                        "-e", "PYTHONDONTWRITEBYTECODE=1", "-v", f"{ROOT}:/work",
                        "-v", f"{fixtures}:/fixtures:ro", os.environ.get("IMAGE", "minik-dev"),
                        "python3", "/work/tools/darwin-compat.py", "--guest", "/fixtures",
                        *(["--prepare"] if prepare else [])], check=True)
    report = {"cpus": int(os.environ.get("CPUS", "2")), "unchanged_host_sha256": hashes,
              "host_cases": expected, "stderr_program_basename_normalized": True,
              "synthetic_abi_probe": True, "readonly_and_unmapped_access_fault": True,
              "iso_sha256": digest(ROOT / "build/darwin/minik.iso")}
    (ROOT / f"build/darwin-compat-{report['cpus']}.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--guest")
    parser.add_argument("--prepare", action="store_true")
    options = parser.parse_args()
    try:
        if options.guest:
            guest(options.guest, options.prepare)
        else:
            host(options.prepare)
    except (OSError, ValueError, AssertionError, subprocess.CalledProcessError) as error:
        parser.exit(1, f"Darwin compatibility failed: {error}\n")
