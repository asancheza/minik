#!/usr/bin/env python3
"""Real large jq HTTPS install/health/recovery on disposable MinikFS disks."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile
import time

import packages as pkg
from smoke import Minik, ROOT, contains, free_pages
import tls


def build_iso(server, key):
    baseline = Path(os.environ.get("MINIK_TEST_ISO", ROOT / "build/ports-jq/native.iso"))
    original = hashlib.sha256(baseline.read_bytes()).digest()
    public = key.with_suffix(".der")
    pkg.command("openssl", "pkey", "-in", key, "-pubout", "-outform", "DER",
                "-out", public)
    env = dict(os.environ, MINIK_TLS_TEST_CA=str(tls.FIXTURES / "ca.pem"),
               MINIK_PKG_TESTING="1", MINIK_PKG_TEST_KEY=str(public),
               MINIK_PKG_TEST_URL=f"https://10.0.2.2:{server.server_address[1]}/pkg/",
               CARGO_TARGET_DIR="target/pkg-jq-test", CARGO_BUILD_JOBS="2")
    iso = ROOT / "build/ports-jq/pkg-test.iso"
    with (ROOT / "build/ports-jq/pkg-test-build.log").open("w") as log:
        subprocess.run(["make", "-j2", "image",
                        "OUT=target/pkg-jq-test/x86_64-unknown-none/release",
                        "EMBEDDED_USER_DIR=target/pkg-jq-test/x86_64-unknown-none/release/embedded",
                        "MICROPYTHON_BUILD=/work/build/ports-jq/pkg-test-micropython",
                        "ISO_ROOT=build/ports-jq/pkg-test-iso", f"ISO={iso}"],
                       cwd=ROOT, env=env, stdout=log, stderr=subprocess.STDOUT, check=True)
    assert hashlib.sha256(baseline.read_bytes()).digest() == original
    return iso


def checks(server, root, key, iso, cpus):
    (ROOT / f"build/ports-jq/pkg-results-{cpus}.json").unlink(missing_ok=True)
    payload = (ROOT / "build/ports-jq/jq").read_bytes()
    assert 262144 < len(payload) <= 1048576
    entries = []
    for name in ["jq", "fresh", "badelf", "limit"]:
        data = b"x" + payload[1:] if name == "badelf" else payload
        if name == "limit":
            data = data.ljust(1048576, b"\0")
        path = f"{name}-1.0.0.elf"
        server.files[path] = data
        entries.append(dict(name=name, version="1.0.0", path=path, size=len(data),
                            sha256=hashlib.sha256(data).hexdigest(), depends=[]))
    catalog = dict(format=2, arch="x86_64", abi=1, serial=100,
                   expires=int(time.time()) + 86400, packages=entries)
    pkg.sign(server, catalog, key, root)
    disk = root / f"jq-{cpus}.img"
    pkg.provision(disk, version=4)

    def boot():
        guest = Minik(cpus=cpus, iso=iso, disk=disk)
        guest.until("minik> ")
        return guest

    def close(guest):
        with (ROOT / f"build/ports-jq/pkg-native-{cpus}.log").open("ab") as log:
            log.write(guest.transcript)
        guest.close()

    def copy_file(guest, source, target):
        contains(guest.command(
            f"python -c a=open('{source}','rb'); b=open('{target}','wb'); "
            "exec(\"while True:\\n d=a.read(4096)\\n if not d: break\\n b.write(d)\"); "
            "a.close(); b.close(); print('copied')"), "copied\n")

    guest = boot()
    try:
        baseline = free_pages(guest.command("mem"))
        contains(guest.command("pkg update"), "updated signed catalog")
        fresh = "fresh-1.0.0.elf"
        server.files[fresh] = b"x" + payload[1:]
        pkg.rejected(guest, "pkg install fresh", "SHA-256 mismatch")
        contains(guest.command("control stat /data/apps/.stage"), "not found")
        server.files[fresh] = payload[:-1]
        server.short = fresh
        pkg.rejected(guest, "pkg install fresh", "truncated")
        server.short = None
        server.files[fresh] = payload
        contains(guest.command("control stat /data/apps/.stage"), "not found")
        del server.files[fresh]
        pkg.rejected(guest, "pkg install fresh", "HTTP status rejected (404)")
        server.files[fresh] = payload
        pkg.rejected(guest, "pkg install badelf", "Elf")
        contains(guest.command("control stat /data/apps/badelf"), "not found")
        contains(guest.command("control stat /data/apps/.stage"), "not found")
        contains(guest.command("pkg install jq"), "installed jq 1.0.0")
        pkg.rejected(guest, "pkg install limit", "TLS failed (-0x6800")
        contains(guest.command("control stat /data/apps/limit"), "not found")
        contains(guest.command("control stat /data/apps/.stage"), "not found")
        contains(guest.command("control stat /data/apps/.txn"), "not found")
        assert "limit" not in guest.command("pkg list")
        contains(guest.command("pkg verify jq"), "jq 1.0.0 verified")
        assert free_pages(guest.command("mem")) == baseline
        contains(guest.command("pkg run jq --version"), "jq-1.8.2\n")
        contains(guest.command("pkg run jq -Mnc --arg word 'a b' '$word'"), '"a b"\n')
        contains(guest.command("pkg run jq -Mnc --arg word '' '$word'"), '""\n')
        guest.command("export JQ_NATIVE=pkg")
        contains(guest.command("pkg run jq -Mnc '$ENV.JQ_NATIVE'"), '"pkg"\n')
        contains(guest.command("pkg run jq -Mnc '0.1+0.2'"), "0.30000000000000004\n")
        contains(guest.command("pkg run jq -Mnc 'pow(9.000000000000002;0.5)'"),
                 "3.0000000000000004\n")
        saved = server.files
        server.files = {}
        try:
            for _ in range(3):
                contains(guest.command("pkg verify jq"), "jq 1.0.0 verified")
                contains(guest.command("pkg doctor"), "jq 1.0.0 verified")
                contains(guest.command("control run 1001 77 0 pkg verify jq"),
                         "jq 1.0.0 verified")
                contains(guest.command("control run 1001 77 0 pkg doctor"),
                         "jq 1.0.0 verified")
                contains(guest.command("pkg clean"), "cleaned 0 temporary files")
                assert free_pages(guest.command("mem")) == baseline
        finally:
            server.files = saved
        copy_file(guest, "/data/apps/jq", "/data/savedjq")
        copy_file(guest, "/data/apps/.state", "/data/savedstate")
        guest.command("control chmod 600 /data/apps/jq")
        pkg.rejected(guest, "pkg verify jq", "permissions changed")
        guest.command("control chmod 555 /data/apps/jq")
        guest.command("python -c f=open('/data/apps/jq','r+b'); f.write(b'x'); f.close()")
        pkg.rejected(guest, "pkg doctor", "SHA-256 mismatch")
        invalid_digest = hashlib.sha256(b"x" + payload[1:]).hexdigest()
        guest.command("python -c d=open('/data/savedstate').read(); "
                      "open('/data/apps/.state','w').write(d.replace("
                      f"'{hashlib.sha256(payload).hexdigest()}','{invalid_digest}'))")
        pkg.rejected(guest, "pkg verify jq", "Elf")
        copy_file(guest, "/data/savedstate", "/data/apps/.state")
        guest.command("write /data/apps/jq partial")
        pkg.rejected(guest, "pkg verify jq", "SHA-256 mismatch")
        copy_file(guest, "/data/savedjq", "/data/apps/jq")
        guest.command("control chmod 555 /data/apps/jq")
        copy_file(guest, "/data/savedjq", "/data/apps/.stage")
        guest.command("control chmod 600 /data/apps/.stage")
        contains(guest.command("pkg clean"), f"cleaned 1 temporary files ({len(payload)} bytes)")
        contains(guest.command("pkg verify jq"), "jq 1.0.0 verified")
        guest.command("write /tmp/pkg-cut intent")
        launched = guest.command("pkg install fresh &")
        job = re.search(r"\[(\d+)\] (\d+)", launched)
        assert job, launched
        if "pkg: TEST phase intent" not in launched:
            guest.until("pkg: TEST phase intent", timeout=120)
        guest.command(f"kill {job[2]}")
        guest.command("jobs")
        guest.halt()
    finally:
        close(guest)
    guest = boot()
    try:
        pkg.rejected(guest, "pkg clean", "interrupted package transaction")
        contains(guest.command("control stat /data/apps/.txn"), "size=")
        guest.command("write /tmp/pkg-cut disabled")
        contains(guest.command("pkg install fresh"), "already installed")
        contains(guest.command("pkg verify fresh"), "fresh 1.0.0 verified")
        contains(guest.command("pkg run fresh --version"), "jq-1.8.2\n")
        contains(guest.command("control stat /data/apps/.txn"), "not found")
        guest.halt()
    finally:
        close(guest)
    legacy = root / f"jq-v3-{cpus}.img"
    pkg.provision(legacy, version=3)
    guest = Minik(cpus=cpus, iso=iso, disk=legacy)
    try:
        guest.until("minik> ")
        contains(guest.command("pkg update"), "updated signed catalog")
        pkg.rejected(guest, "pkg install jq", "large artifacts require")
        contains(guest.command("control stat /data/apps/jq"), "not found")
        guest.halt()
    finally:
        close(guest)
    (ROOT / f"build/ports-jq/pkg-results-{cpus}.json").write_text(
        json.dumps(dict(cpus=cpus, guest_mib=128, artifact_bytes=len(payload),
                        artifact_sha256=hashlib.sha256(payload).hexdigest(),
                        test_iso_sha256=hashlib.sha256(iso.read_bytes()).hexdigest(),
                        harness_sha256=hashlib.sha256(Path(__file__).read_bytes()).hexdigest(),
                        trust="disposable test-only P-256 SPKI and CA",
                        result="PASS",
                        checks=["signed HTTPS actual jq install/readback",
                                "exact 1 MiB TLS -0x6800 rejection and stage cleanup",
                                "quoted/empty argv and adjacent binary64 pow",
                                "offline verify/doctor/clean and frame recovery",
                                "corruption/truncation/ELF/0555 rejection",
                                "full-size stage cleanup",
                                "published intent preserved and reboot recovery",
                                "oversized v3 rejection"]),
                   indent=2) + "\n")
    print(f"PASS native large jq HTTPS install/run/health/cleanup/recovery, CPUs={cpus}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cpus", nargs="+", type=int, choices=(1, 2, 4), default=[1])
    parser.add_argument("--foundations-ready", action="store_true")
    args = parser.parse_args()
    if not args.foundations_ready:
        parser.error("native guests deferred until coordinator foundation readiness")
    with tempfile.TemporaryDirectory(prefix="pkg-jq-", dir=ROOT / "build/ports-jq") as directory:
        root = Path(directory)
        key = root / "test-key.pem"
        pkg.command("openssl", "genpkey", "-algorithm", "EC", "-pkeyopt",
                    "ec_paramgen_curve:P-256", "-out", key)
        tls.certificates()
        server = pkg.Server()
        try:
            iso = build_iso(server, key)
            for cpus in args.cpus:
                checks(server, root, key, iso, cpus)
        finally:
            server.close()


if __name__ == "__main__":
    main()
