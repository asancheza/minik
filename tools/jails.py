#!/usr/bin/env python3
"""Bounded native jails in actual 128 MiB guests, using only private disk images."""
import argparse
from pathlib import Path
import runpy
import tempfile
from smoke import Minik, ROOT, contains, free_pages


def exercise(cpus, disk=None):
    guest = Minik(cpus=cpus, disk=disk, capture=f"jails-{cpus}-{bool(disk)}.pcap")
    root = "/data/private" if disk else "/bin"
    program = f"{root}/probe"
    try:
        guest.until("minik> ")
        baseline = free_pages(guest.command("mem"))
        contains(guest.command("control jail-info"), "jail=0 network=1")
        contains(guest.command("control jail /bin 1001 77 0 /echo bounded"), "bounded\n")
        output = guest.command("control jail /bin 1001 77 0 /control jail-info")
        contains(output, "network=0")
        assert "jail=0 " not in output, output
        assert guest.command(f"control chmod 777 {root}") == "minik> "
        for _ in range(3):
            contains(guest.command(f"{program} jail {root}", timeout=60),
                     "jail: escape/FD/identity/visibility/descendants/cleanup OK")
            assert free_pages(guest.command("mem")) == baseline, "jail leaked frames"
            contains(guest.command("cat /tmp/jail-secret"), "outside-secret")
            contains(guest.command("probe fs-ram", timeout=60),
                     "filesystem rename/unlink/cwd/leases/resources OK")
        contains(guest.command(f"{program} jail-peers {root}", timeout=60),
                 "jail: same-UID peers hidden and host retirement OK")
        assert free_pages(guest.command("mem")) == baseline
        contains(guest.command("control create 1"), "group=2")
        assert guest.command("control limit 2 0 2 0") == "minik> "
        contains(guest.command(f"control jail {root} 1001 77 2 /probe jail-quota"),
                 "jail: inherited quota OK")
        contains(guest.command("control group 2"), "pages=0/0 tasks=0/2 processes=0")
        assert guest.command("control remove 2") == "minik> "
        contains(guest.command(f"control jail {root} 1001 77 0 /probe child"), "sh: exit status 37")
        contains(guest.command("probe jail-cleanup"), "jail: host cleanup OK")
        assert free_pages(guest.command("mem")) == baseline
        assert guest.command(f"control chmod 755 {root}") == "minik> "
        guest.halt()
        print(f"PASS jails: CPUs={cpus}, {'v4 disk' if disk else 'RAM'}, "
              "escape, FD/pipe/socket sanitization, identity, views, descendants, quotas, cleanup")
    except Exception:
        print(guest.transcript.decode(errors="replace"))
        raise
    finally:
        (ROOT / f"build/jails-{cpus}-{bool(disk)}.log").write_bytes(guest.transcript)
        guest.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cpus", nargs="+", type=int, choices=(1, 2, 4), default=[1, 2, 4])
    args = parser.parse_args()
    provision = runpy.run_path(str(ROOT / "tools/disk-image.py"))["provision"]
    formats = runpy.run_path(str(ROOT / "tools/upgrade-image.py"))
    with tempfile.TemporaryDirectory(prefix="jails-", dir=ROOT / "build") as directory:
        blank = Path(directory) / "blank.img"
        provision(blank, version=4)
        guest = Minik(network=False, disk=blank)
        try:
            contains(guest.until("minik> "), "/data mounted (v4")
            guest.halt()
        finally:
            guest.close()
        for cpus in args.cpus:
            exercise(cpus)
            disk = Path(directory) / f"private-{cpus}.img"
            formats["upgrade"](blank, disk, version=4, additions=[
                f"/data/private/probe={ROOT / 'target/x86_64-unknown-none/release/embedded/probe'}"
            ])
            exercise(cpus, disk)
            formats["validate_image"](disk.read_bytes())


if __name__ == "__main__":
    main()
