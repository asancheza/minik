#!/usr/bin/env python3
"""Signed HTTPS lifecycle and real phase-cut reboots on private v4 disks."""
import copy
import hashlib
import re
import runpy
import shutil
import sys
import tempfile
import time

sys.dont_write_bytecode = True
import packages as pkg
from smoke import ROOT, contains, free_pages


def catalog(server, payload, definitions, serial):
    entries = []
    for name, version, requirements in definitions:
        data = payload + (b"TESTONLY-version2\n" if version == "2.0.0" else b"")
        path = f"{name}-{version}.elf"
        server.files[path] = data
        entries.append(dict(name=name, version=version, path=path, size=len(data),
                            sha256=hashlib.sha256(data).hexdigest(),
                            depends=[dict(name=n, version=v) for n, v in requirements]))
    return dict(format=2, arch="x86_64", abi=1, serial=serial,
                expires=int(time.time()) + 86400, packages=entries)


def health_checks(guest, server, payload):
    """Real native offline reads and tightly bounded pre-intent cleanup."""
    def copy_file(source, target):
        contains(guest.command(
            f"python -c a=open('{source}','rb'); b=open('{target}','wb'); "
            "exec(\"while True:\\n d=a.read(4096)\\n if not d: break\\n b.write(d)\"); "
            "a.close(); b.close(); print('copied')"), "copied\n")

    baseline = free_pages(guest.command("mem"))
    saved = server.files
    server.files = {}
    try:
        for _ in range(3):
            contains(guest.command("pkg verify"), "app 1.0.0 verified")
            contains(guest.command("pkg verify base"), "base 1.0.0 verified")
            doctor = guest.command("pkg doctor")
            contains(doctor, "app requires base@1.0.0; recorded 1.0.0 (installed)")
            contains(doctor, "base: no recorded dependencies")
            contains(guest.command("control run 1001 77 0 pkg doctor"), "app 1.0.0 verified")
            contains(guest.command("control run 1001 77 0 pkg verify app"), "app 1.0.0 verified")
            contains(guest.command("pkg clean"), "cleaned 0 temporary files (0 bytes)")
            assert free_pages(guest.command("mem")) == baseline
        pkg.rejected(guest, "control run 1001 77 0 pkg clean", "requires uid 0")
        pkg.rejected(guest, "pkg verify absent", "not installed")
        for command in ("pkg verify app extra", "pkg verify ../app", "pkg doctor extra", "pkg clean extra"):
            pkg.rejected(guest, command, "usage:")
        copy_file("/data/apps/app", "/data/savedapp")
        guest.command("python -c exec(\"for p in ['.state','.catalog']:\\n"
                      " open('/tmp/saved'+p,'wb').write(open('/data/apps/'+p,'rb').read())\")")
        guest.command("control chmod 600 /data/apps/app")
        pkg.rejected(guest, "pkg verify app", "permissions changed")
        guest.command("write /data/apps/app partial")
        output = pkg.rejected(guest, "pkg verify", "SHA-256 mismatch")
        contains(output, "base 1.0.0 verified")
        guest.command("write /data/apps/.stage leftover")
        pkg.rejected(guest, "pkg clean", "SHA-256 mismatch")
        contains(guest.command("cat /data/apps/.stage"), "leftover")
        copy_file("/data/savedapp", "/data/apps/app")
        guest.command("python -c f=open('/data/apps/app','r+b'); f.write(b'x'); f.close()")
        pkg.rejected(guest, "pkg doctor", "SHA-256 mismatch")
        # A matching local digest cannot turn a non-ELF payload into a valid app.
        invalid = b"x" + payload[1:]
        guest.command("python -c d=open('/tmp/saved.state').read(); open('/data/apps/.state','w').write("
                      f"d.replace('{hashlib.sha256(payload).hexdigest()}',"
                      f"'{hashlib.sha256(invalid).hexdigest()}'))")
        pkg.rejected(guest, "pkg verify app", "Elf")
        copy_file("/data/savedapp", "/data/apps/app")
        guest.command("control chmod 555 /data/apps/app")
        guest.command("python -c d=open('/tmp/saved.state').read(); open('/data/apps/.state','w').write(d.replace('base@1.0.0','base@9.0.0'))")
        output = pkg.rejected(guest, "pkg doctor", "VersionConflict")
        contains(output, "app requires base@9.0.0; recorded 1.0.0 (installed)")
        pkg.rejected(guest, "pkg verify app", "VersionConflict")
        pkg.rejected(guest, "pkg clean", "VersionConflict")
        guest.command("write /data/apps/.state corrupt")
        for command in ("pkg verify", "pkg doctor", "pkg clean"):
            pkg.rejected(guest, command, "State")
        contains(guest.command("cat /data/apps/.stage"), "leftover")
        guest.command("python -c d=open('/tmp/saved.state','rb').read(); open('/data/apps/.state','wb').write(d)")
        # All paths are preflighted before any unlink; unknown files are preserved.
        guest.command("write /data/apps/.txn-new partial")
        guest.command("control chmod 777 /data/apps/.txn-new")
        pkg.rejected(guest, "pkg clean", "unsafe path")
        contains(guest.command("cat /data/apps/.stage"), "leftover")
        guest.command("control chmod 600 /data/apps/.txn-new")
        guest.command("write /data/apps/.state-new partial")
        guest.command("write /data/apps/.catalog-new partial")
        guest.command("write /data/apps/unknown keep-me")
        guest.command("python -c f=open('/data/apps/.catalog-new','wb'); "
                      "exec(\"for i in range(4): f.write(b'x'*4096)\"); f.write(b'x'*129); f.close()")
        pkg.rejected(guest, "pkg clean", "exceeds package bound")
        contains(guest.command("cat /data/apps/.stage"), "leftover")
        guest.command("write /data/apps/.catalog-new partial")
        contains(guest.command("pkg doctor"), "leftover /data/apps/.stage")
        contains(guest.command("pkg clean"), "cleaned 4 temporary files")
        for path in (".stage", ".txn-new", ".state-new", ".catalog-new"):
            contains(guest.command(f"control stat /data/apps/{path}"), "not found")
        contains(guest.command("cat /data/apps/unknown"), "keep-me")
        contains(guest.command("pkg verify"), "app 1.0.0 verified")
        contains(guest.command("python -c print(all(open('/tmp/saved'+p,'rb').read()=="
                               "open('/data/apps/'+p,'rb').read() for p in ['.state','.catalog']))"), "True\n")
        guest.command("write /data/apps/.catalog corrupt")
        contains(guest.command("pkg doctor"), "app 1.0.0 verified")
        guest.command("python -c d=open('/tmp/saved.catalog','rb').read(); open('/data/apps/.catalog','wb').write(d)")
        # Hold the same advisory inode lock in a genuine competing process.
        guest.command("write /tmp/pkg-cut catalog-staged")
        server.files = saved
        launched = guest.command("pkg update &")
        job = re.search(r"\[(\d+)\] (\d+)", launched)
        assert job, launched
        if "pkg: TEST phase catalog-staged" not in launched:
            guest.until("pkg: TEST phase catalog-staged", timeout=60)
        for command in ("pkg verify", "pkg doctor", "pkg clean"):
            pkg.rejected(guest, command, "would block")
        contains(guest.command("jobs"), "pkg update")
        guest.command(f"kill {job[2]}")
        guest.command("jobs")
        guest.command("write /tmp/pkg-cut disabled")
        contains(guest.command("pkg clean"), "cleaned 1 temporary files")
        assert free_pages(guest.command("mem")) == baseline
    finally:
        server.files = saved


def checks(server, root, key, payload):
    disk = root / "lifecycle.img"
    pkg.provision(disk, version=4)
    original = catalog(server, payload, [
        ("app", "1.0.0", [("base", "1.0.0")]),
        ("base", "1.0.0", []), ("leaf", "1.0.0", []),
    ], 100)
    pkg.sign(server, original, key, root)
    guest = pkg.boot(disk)
    try:
        baseline = free_pages(guest.command("mem"))
        contains(guest.command("pkg update"), "updated signed catalog")
        pkg.rejected(guest, "pkg doctor", "health unknown")
        installed = guest.command("pkg install app")
        assert installed.index("installed base") < installed.index("installed app"), installed
        health_checks(guest, server, payload)
        contains(guest.command("pkg run app dependencies-ready"), "dependencies-ready\n")
        contains(guest.command("control run 1001 77 0 pkg run app unprivileged-v4"), "unprivileged-v4\n")
        pkg.rejected(guest, "control run 1001 77 0 pkg remove app", "requires uid 0")
        pkg.rejected(guest, "pkg remove base", "required by an installed package")
        conflict = catalog(server, payload, [
            ("app", "1.0.0", [("base", "1.0.0")]), ("base", "2.0.0", []),
        ], 101)
        pkg.sign(server, conflict, key, root)
        contains(guest.command("pkg update"), "updated signed catalog")
        pkg.rejected(guest, "pkg upgrade base", "VersionConflict")
        contains(guest.command("pkg list"), "base 1.0.0 installed")
        # A graph is not one atomic commit: base can finish before app fails.
        partial = catalog(server, payload, [
            ("app", "2.0.0", [("base", "2.0.0")]), ("base", "2.0.0", []),
        ], 101)
        pkg.sign(server, partial, key, root)
        contains(guest.command("pkg update"), "updated signed catalog")
        good = server.files["app-2.0.0.elf"]
        server.files["app-2.0.0.elf"] = bytes(len(good))
        failed = pkg.rejected(guest, "pkg upgrade app", "SHA-256 mismatch")
        contains(failed, "installed base 2.0.0")
        pkg.rejected(guest, "pkg list", "VersionConflict")
        pkg.rejected(guest, "pkg run app", "VersionConflict")
        pkg.rejected(guest, "pkg doctor", "VersionConflict")
        pkg.rejected(guest, "pkg verify", "VersionConflict")
        pkg.rejected(guest, "pkg clean", "VersionConflict")
        server.files["app-2.0.0.elf"] = good
        contains(guest.command("pkg upgrade app"), "installed app 2.0.0")
        contains(guest.command("pkg remove app"), "removed app")
        contains(guest.command("pkg remove base"), "removed base")
        # Restore A1 to test changes to a later catalog without upgrading it.
        # Serial rollback remains forbidden; only content is restored.
        original["serial"] = 101
        pkg.sign(server, original, key, root)
        contains(guest.command("pkg update"), "updated signed catalog")
        contains(guest.command("pkg install app"), "installed app 1.0.0")
        # Latest catalog must never replace installed dependency requirements.
        newer = catalog(server, payload, [
            ("app", "2.0.0", [("leaf", "1.0.0")]),
            ("base", "1.0.0", []), ("leaf", "1.0.0", []),
        ], 101)
        pkg.sign(server, newer, key, root)
        contains(guest.command("pkg update"), "updated signed catalog")
        contains(guest.command("pkg run app no-invented-leaf"), "no-invented-leaf\n")
        pkg.rejected(guest, "pkg remove base", "required by an installed package")
        contains(guest.command("control stat /data/apps/leaf"), "not found")
        pkg.rejected(guest, "pkg install app", "use pkg upgrade")
        contains(guest.command("pkg upgrade app"), "installed app 2.0.0")
        contains(guest.command("pkg list"), "leaf 1.0.0 installed")
        contains(guest.command("pkg remove base"), "removed base")
        pkg.rejected(guest, "pkg remove leaf", "required by an installed package")
        contains(guest.command("pkg remove app"), "removed app")
        contains(guest.command("pkg remove leaf"), "removed leaf")
        assert free_pages(guest.command("mem")) == baseline
        # Unknown, conflict and cycle graphs fail before payloads/receipts.
        for definitions, expected in [
            ([("bad", "1.0.0", [("absent", "1.0.0")])], "UnknownDependency"),
            ([("bad", "1.0.0", [("base", "9.0.0")]), ("base", "1.0.0", [])], "VersionConflict"),
            ([("bad", "1.0.0", [("bad", "1.0.0")])], "Cycle"),
        ]:
            broken = catalog(server, payload, definitions, 102)
            pkg.sign(server, broken, key, root)
            contains(guest.command("pkg update"), "updated signed catalog")
            pkg.rejected(guest, "pkg install bad", expected)
            contains(guest.command("control stat /data/apps/bad"), "not found")
        # Actual numeric upgrade, repeat, downgrade and same-version drift.
        first = catalog(server, payload, [("fixture", "1.0.0", [])], 103)
        pkg.sign(server, first, key, root)
        contains(guest.command("pkg update"), "updated signed catalog")
        contains(guest.command("pkg install fixture"), "installed fixture 1.0.0")
        guest.halt()
    except Exception:
        sys.stderr.write(guest.transcript.decode(errors="replace")[-20000:])
        raise
    finally:
        pkg.close(guest)
    baseline_disk = root / "baseline.img"
    shutil.copyfile(disk, baseline_disk)
    second = catalog(server, payload, [("fixture", "2.0.0", []), ("fresh", "2.0.0", [])], 104)
    pkg.sign(server, second, key, root)
    guest = pkg.boot(disk)
    try:
        contains(guest.command("pkg update"), "updated signed catalog")
        good = server.files["fixture-2.0.0.elf"]
        server.files["fixture-2.0.0.elf"] = bytes(len(good))
        pkg.rejected(guest, "pkg upgrade fixture", "SHA-256 mismatch")
        contains(guest.command("pkg list"), "fixture 1.0.0 installed")
        contains(guest.command("pkg run fixture old-survives"), "old-survives\n")
        server.files["fixture-2.0.0.elf"] = good
        contains(guest.command("control create 1"), "group=2")
        # The bounded verifier now fits under 300 frames; constrain runtime allocation.
        guest.command("control limit 2 260 4 0")
        output = pkg.rejected(guest, "control run 0 0 2 pkg upgrade fixture", "quota")
        contains(output, "pkg: TEST REPOSITORY/TRUST")
        contains(guest.command("control group 2"), "pages=0/260 tasks=0/4 processes=0")
        guest.command("control remove 2")
        contains(guest.command("pkg list"), "fixture 1.0.0 installed")
        contains(guest.command("pkg upgrade"), "installed fixture 2.0.0")
        for _ in range(3):
            contains(guest.command("pkg upgrade fixture"), "already installed")
            contains(guest.command("pkg remove fixture"), "removed fixture")
            contains(guest.command("pkg install fixture"), "installed fixture 2.0.0")
        # Even a higher serial cannot authorize a package downgrade.
        first["serial"] = 105
        pkg.sign(server, first, key, root)
        contains(guest.command("pkg update"), "updated signed catalog")
        pkg.rejected(guest, "pkg upgrade fixture", "downgrade")
        second["serial"] = 106
        pkg.sign(server, second, key, root)
        contains(guest.command("pkg update"), "updated signed catalog")
        changed = copy.deepcopy(second)
        changed["serial"] = 107
        changed["packages"][0]["depends"] = [dict(name="fresh", version="2.0.0")]
        pkg.sign(server, changed, key, root)
        contains(guest.command("pkg update"), "updated signed catalog")
        pkg.rejected(guest, "pkg upgrade fixture", "same-version")
        guest.halt()
    except Exception:
        sys.stderr.write(guest.transcript.decode(errors="replace")[-20000:])
        raise
    finally:
        pkg.close(guest)
    # One package per transaction: cut actual syscalls, not synthetic disk metadata.
    second["serial"] = 108
    pkg.sign(server, second, key, root)
    cut_base = root / "cut-base.img"
    shutil.copyfile(baseline_disk, cut_base)
    guest = pkg.boot(cut_base)
    try:
        contains(guest.command("pkg update"), "updated signed catalog")
        guest.halt()
    finally:
        pkg.close(guest)
    phases = ["stage", "intent-staged", "intent", "activate", "state-staged", "state", "clear"]
    for operation, name in [("install", "fresh"), ("upgrade", "fixture"), ("remove", "fixture")]:
        for phase in phases:
            image = root / f"cut-{operation}-{phase}.img"
            shutil.copyfile(cut_base, image)
            guest = pkg.boot(image)
            try:
                guest.command(f"write /tmp/pkg-cut {phase}")
                guest.process.stdin.write(f"pkg {operation} {name}\r".encode())
                guest.process.stdin.flush()
                guest.until(f"pkg: TEST phase {phase}", timeout=60)
                assert f"pkg: installed {name}" not in guest.pending.decode(errors="replace")
            finally:
                pkg.close(guest)  # hard QEMU termination; no halt/flush command
            guest = pkg.boot(image)
            try:
                committed = phase not in ("stage", "intent-staged")
                if committed and phase != "clear":
                    pkg.rejected(guest, "pkg list", "interrupted package transaction")
                    pkg.rejected(guest, f"pkg run {name}", "interrupted package transaction")
                    for command in ("pkg verify", "pkg doctor", "pkg clean"):
                        pkg.rejected(guest, command, "interrupted package transaction")
                if operation == "install" and phase == "intent":
                    guest.command("python -c d=open('/data/apps/.txn').read(); open('/tmp/intent','w').write(d)")
                    guest.command("write /data/apps/.txn truncated")
                    pkg.rejected(guest, "pkg recover", "State")
                    pkg.rejected(guest, "pkg list", "interrupted package transaction")
                    guest.command("python -c d=open('/tmp/intent').read(); open('/data/apps/.txn','w').write(d)")
                    guest.command("control chmod 777 /data/apps/.stage")
                    pkg.rejected(guest, "pkg recover", "unsafe path")
                    guest.command("control chmod 555 /data/apps/.stage")
                    guest.command("python -c d=open('/data/apps/.state').read(); open('/tmp/state','w').write(d)")
                    guest.command("write /data/apps/.state corrupt")
                    pkg.rejected(guest, "pkg recover", "transaction/state mismatch")
                    guest.command("python -c d=open('/tmp/state').read(); open('/data/apps/.state','w').write(d)")
                    guest.command("control chmod 600 /data/apps/.stage")
                    guest.command("write /data/apps/.stage partial")
                    pkg.rejected(guest, "pkg recover", "SHA-256 mismatch")
                    contains(guest.command("control stat /data/apps/fresh"), "not found")
                    contains(guest.command(
                        f"curl -o /data/apps/.stage https://10.0.2.2:{server.server_address[1]}/pkg/fresh-2.0.0.elf"),
                        "saved")
                    guest.command("control chmod 555 /data/apps/.stage")
                served = server.files
                server.files = {}  # recovery/run cannot depend on available HTTPS files
                try:
                    contains(guest.command("pkg recover"), "package transaction")
                finally:
                    server.files = served
                listing = guest.command("pkg list")
                if operation == "remove" and committed:
                    assert "fixture" not in listing, listing
                    contains(guest.command("control stat /data/apps/fixture"), "not found")
                elif operation == "install" and not committed:
                    assert "fresh" not in listing, listing
                    contains(guest.command("control stat /data/apps/fresh"), "not found")
                else:
                    version = "2.0.0" if committed and operation != "remove" else "1.0.0"
                    contains(listing, f"{name} {version} installed")
                    contains(guest.command(f"pkg run {name} phase-reboot-ok"), "phase-reboot-ok\n")
                contains(guest.command("pkg recover"), "no pending package transaction")
                guest.halt()
            except Exception:
                sys.stderr.write(guest.transcript.decode(errors="replace")[-20000:])
                raise
            finally:
                pkg.close(guest)
    newer_catalog = catalog(server, payload, [("fixture", "3.0.0", [])], 109)
    for phase in ("catalog-staged", "catalog"):
        pkg.sign(server, newer_catalog, key, root)
        image = root / f"cut-{phase}.img"
        shutil.copyfile(cut_base, image)
        guest = pkg.boot(image)
        try:
            guest.command(f"write /tmp/pkg-cut {phase}")
            guest.process.stdin.write(b"pkg update\r")
            guest.process.stdin.flush()
            guest.until(f"pkg: TEST phase {phase}", timeout=60)
        finally:
            pkg.close(guest)
        guest = pkg.boot(image)
        try:
            version = "2.0.0" if phase == "catalog-staged" else "3.0.0"
            contains(guest.command("pkg search fixture"), f"fixture {version}")
            contains(guest.command("pkg recover"), "no pending package transaction")
            contains(guest.command("control stat /data/apps/.catalog-new"), "not found")
            guest.halt()
        finally:
            pkg.close(guest)
    pkg.sign(server, second, key, root)
    # Real block write error, missing/RO/legacy disks, permissions and node exhaustion.
    io = root / "io.img"
    shutil.copyfile(cut_base, io)
    before = hashlib.sha256(cut_base.read_bytes()).digest()
    config = root / "io.conf"
    config.write_text('[inject-error]\nevent = "pwritev"\niotype = "write"\nerrno = "5"\n'
                      'sector = "0"\nimmediately = "on"\n')
    guest = pkg.boot(f"blkdebug:{config}:{io}", ",werror=report")
    try:
        pkg.rejected(guest, "pkg upgrade fixture", "storage I/O failed")
    finally:
        pkg.close(guest)
    # v4 may persist undo sectors before the injected primary write failure.
    # The source stays immutable; reboot below verifies recovered logical state.
    assert hashlib.sha256(cut_base.read_bytes()).digest() == before
    guest = pkg.boot(io)
    try:
        contains(guest.command("pkg list"), "fixture 1.0.0 installed")
        guest.halt()
    finally:
        pkg.close(guest)
    for version in (3, 4):
        image = root / f"limits-{version}.img"
        pkg.provision(image, version=version)
        guest = pkg.boot(image)
        try:
            contains(guest.command("pkg update"), "updated signed catalog")
            if version == 3:
                pkg.rejected(guest, "pkg upgrade fixture", "MinikFSv4")
                pkg.rejected(guest, "pkg remove fixture", "MinikFSv4")
                pkg.rejected(guest, "pkg recover", "MinikFSv4")
                contains(guest.command("pkg install fixture"), "installed fixture 2.0.0")
                contains(guest.command("pkg verify"), "fixture 2.0.0 verified")
                contains(guest.command("pkg doctor"), "no recorded dependencies")
                pkg.rejected(guest, "pkg clean", "MinikFSv4")
                pending = next(p for p in second["packages"] if p["name"] == "fresh")
                record = f"P fresh 2.0.0 {pending['size']} {pending['sha256']}\\n"
                guest.command("python -c f=open('/data/apps/.state','a'); f.write('" + record + "'); f.close()")
                guest.command("write /data/apps/fresh partial")
                pkg.rejected(guest, "pkg verify fresh", "health unknown")
                pkg.rejected(guest, "pkg doctor", "health unknown")
            else:
                contains(guest.command("control create 1"), "group=2")
                guest.command("control limit 2 16 4 0")
                pkg.rejected(guest, "control run 0 0 2 pkg install fresh", "quota")
                guest.command("control remove 2")
                guest.command("control chmod 777 /data/apps")
                pkg.rejected(guest, "pkg install fresh", "unsafe path")
                guest.command("control chmod 755 /data/apps")
                contains(guest.command(
                    "python -c exec(\"for i in range(32):\\n try: open('/data/f'+str(i),'w').close()\\n"
                    " except OSError: print('full'); break\")"), "full\n")
                pkg.rejected(guest, "pkg install fresh", "full")
                assert "fresh" not in guest.command("pkg list")
            guest.halt()
        finally:
            pkg.close(guest)
        if version == 3:
            upgraded = root / "legacy-import-v4.img"
            original_hash = hashlib.sha256(image.read_bytes()).digest()
            runpy.run_path(str(ROOT / "tools/upgrade-image.py"))["upgrade"](image, upgraded, version=4)
            guest = pkg.boot(upgraded)
            try:
                contains(guest.command("pkg list"), "fixture 2.0.0 installed")
                contains(guest.command("pkg list"), "fresh 2.0.0 pending")
                contains(guest.command("pkg install fresh"), "installed fresh 2.0.0")
                pkg.sign(server, newer_catalog, key, root)
                contains(guest.command("pkg update"), "updated signed catalog")
                contains(guest.command("pkg upgrade fixture"), "installed fixture 3.0.0")
                contains(guest.command("pkg remove fixture"), "removed fixture")
                contains(guest.command("pkg remove fresh"), "removed fresh")
                guest.halt()
            finally:
                pkg.close(guest)
                pkg.sign(server, second, key, root)
            assert hashlib.sha256(image.read_bytes()).digest() == original_hash
    guest = pkg.boot(cut_base, ",readonly=on")
    readonly_hash = hashlib.sha256(cut_base.read_bytes()).digest()
    try:
        contains(guest.command("pkg verify"), "fixture 1.0.0 verified")
        contains(guest.command("control run 1001 77 0 pkg doctor"), "fixture 1.0.0 verified")
        for command in ("pkg upgrade fixture", "pkg remove fixture", "pkg recover", "pkg clean"):
            pkg.rejected(guest, command, "read-only")
        guest.halt()
    finally:
        pkg.close(guest)
    assert hashlib.sha256(cut_base.read_bytes()).digest() == readonly_hash
    corrupt = root / "health-corrupt.img"
    shutil.copyfile(cut_base, corrupt)
    with corrupt.open("r+b") as output:
        output.write(b"!")
    for image, expected in ((None, "storage device unavailable"), (corrupt, "corrupt")):
        guest = pkg.boot(image)
        try:
            for command in ("pkg verify", "pkg doctor", "pkg clean"):
                pkg.rejected(guest, command, expected)
            guest.halt()
        finally:
            pkg.close(guest)
    bounded = root / "bounded-graph.img"
    pkg.provision(bounded, version=4)
    maximum = catalog(server, payload, [
        (f"p{i}", "1.0.0", [(f"p{j}", "1.0.0") for j in range(i + 1, min(i + 5, 16))])
        for i in range(16)
    ], 110)
    pkg.sign(server, maximum, key, root)
    guest = pkg.boot(bounded)
    try:
        baseline = free_pages(guest.command("mem"))
        contains(guest.command("pkg update"), "updated signed catalog")
        installed = guest.command("pkg install p0", timeout=90)
        assert installed.count("pkg: installed ") == 16, installed
        assert installed.index("installed p15 ") < installed.index("installed p0 "), installed
        assert guest.command("pkg list").count(" installed") == 16
        assert guest.command("pkg verify").count(" verified") == 16
        assert guest.command("pkg doctor").count(" verified") == 16
        contains(guest.command("pkg clean"), "cleaned 0 temporary files")
        contains(guest.command("control create 1"), "group=2")
        guest.command("control limit 2 16 4 0")
        for command in ("pkg verify", "pkg doctor", "pkg clean"):
            pkg.rejected(guest, f"control run 0 0 2 {command}", "quota")
        guest.command("control remove 2")
        assert free_pages(guest.command("mem")) == baseline
        assert guest.command("pkg upgrade", timeout=90).count("already installed") == 16
        assert free_pages(guest.command("mem")) == baseline
        pkg.rejected(guest, "pkg remove p15", "required by an installed package")
        oversized = copy.deepcopy(maximum)
        oversized["packages"][0]["depends"] = [dict(name=f"p{i}", version="1.0.0") for i in range(1, 6)]
        pkg.sign(server, oversized, key, root)
        pkg.rejected(guest, "pkg update", "DependencyLimit")
        oversized = catalog(server, payload, [(f"p{i}", "1.0.0", []) for i in range(17)], 111)
        pkg.sign(server, oversized, key, root)
        pkg.rejected(guest, "pkg update", "Size")
        assert guest.command("pkg list").count(" installed") == 16
        for i in range(16):
            contains(guest.command(f"pkg remove p{i}"), f"removed p{i}")
        assert free_pages(guest.command("mem")) == baseline
        guest.halt()
    except Exception:
        sys.stderr.write(guest.transcript.decode(errors="replace")[-20000:])
        raise
    finally:
        pkg.close(guest)
    print("PASS: signed exact deps, installed reverse-deps, native upgrade/remove/reboot, "
          "23 real package/catalog phase cuts, offline recovery, maximum 16-node graph, "
          "quota/DAC/full/RO/legacy/I/O; offline verify/doctor, corruption/dependency diagnostics, "
          "bounded cleanup/preservation and lock contention")


def main():
    ROOT.joinpath("build").mkdir(exist_ok=True)
    pkg.tls.FIXTURES = ROOT / "build/pkg-tls-fixtures"
    pkg.tls.certificates()
    server = pkg.Server()
    try:
        with tempfile.TemporaryDirectory(prefix="pkg-lifecycle-", dir=ROOT / "build") as directory:
            root = ROOT / directory
            pkg.publisher.init(type("Args", (), dict(directory=root / "private"))())
            key = root / "private/publisher.pem"
            pkg.build_iso(server, root / "private/publisher.der")
            binary = root / "fixture.elf"
            shutil.copyfile(ROOT / "target/x86_64-unknown-none/release/echo", binary)
            pkg.command("x86_64-linux-gnu-strip", "--strip-debug", "--strip-unneeded", binary)
            checks(server, root, key, binary.read_bytes())
    finally:
        server.close()


if __name__ == "__main__":
    main()
