#!/usr/bin/env python3
"""Private native PDF core diagnostic; not a GUI or screenshot proof."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import tempfile

from smoke import Minik, ROOT, free_pages
from minikwm import Monitor, key, provision, upgrade


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def boot(guest, socket, cli_menu):
    if cli_menu:
        guest.until("Command line", timeout=90)
        monitor = Monitor(socket)
        try:
            key(monitor, "down")
            key(monitor, "ret")
        finally:
            monitor.close()
    guest.until("minik> ", timeout=90)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", type=Path, required=True)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--cpus", type=int, choices=(2, 4), required=True)
    parser.add_argument("--cli-menu", action="store_true",
                        help="Select the second, command-line Limine entry using PS/2")
    parser.add_argument("--evidence", type=Path, required=True)
    args = parser.parse_args()
    args.iso, args.binary = args.iso.resolve(), args.binary.resolve()
    assert args.iso.is_file() and args.binary.is_file()
    assert args.binary.stat().st_size <= 1024 * 1024
    args.evidence.mkdir(parents=True, exist_ok=True)
    root = Path(tempfile.mkdtemp(prefix="pdf-cli-", dir=args.evidence)).resolve()
    blank, disk = root / "blank.img", root / "pdf.img"
    fixtures = ROOT / "packages/preview/fixtures"
    pdf = (fixtures / "multipage.pdf").read_bytes()
    (root / "truncated.pdf").write_bytes(pdf[:len(pdf) // 2])
    (root / "oversize.pdf").write_bytes(pdf + b" " * (256 * 1024 + 1 - len(pdf)))
    at = pdf.rindex(b" /Root 1 0 R ")
    (root / "encrypted-marker.pdf").write_bytes(
        pdf[:at] + b" /Encrypt << /Filter /Standard /V 1 >> " + pdf[at:])
    provision(blank)
    guest = Minik(iso=args.iso, disk=blank, network=False, cpus=args.cpus,
                  qmp=root / "format.sock" if args.cli_menu else None)
    try:
        boot(guest, root / "format.sock", args.cli_menu)
        guest.halt()
    finally:
        (root / "format.log").write_bytes(guest.transcript)
        guest.close()
    additions = [f"/data/preview={args.binary}",
                 f"/data/preview-proof.pdf={fixtures / 'multipage.pdf'}"]
    additions += [f"/data/{name}={path}" for name, path in (
        ("unsupported.pdf", fixtures / "unsupported.pdf"),
        ("decode-budget.pdf", fixtures / "decode-budget.pdf"),
        ("encrypted.pdf", fixtures / "encrypted.pdf"),
        ("truncated.pdf", root / "truncated.pdf"),
        ("oversize.pdf", root / "oversize.pdf"),
        ("encrypted-marker.pdf", root / "encrypted-marker.pdf"))]
    upgrade(blank, disk, additions=additions)
    guest = Minik(iso=args.iso, disk=disk, network=False, cpus=args.cpus,
                  qmp=root / "qmp.sock" if args.cli_menu else None)
    outputs = {}
    rejected = {
        "unsupported.pdf": "Unsupported PDF: render_operator_unsupported",
        "decode-budget.pdf": "OutputLimit { limit: 262144 }",
        "truncated.pdf": "malformed startxref",
        "oversize.pdf": "PDF exceeds 256 KiB file budget",
        "encrypted-marker.pdf": "encrypted PDF stream",
        "encrypted.pdf": "encrypted PDF stream",
    }
    try:
        boot(guest, root / "qmp.sock", args.cli_menu)
        baseline = free_pages(guest.command("mem"))
        for name in ("preview-proof.pdf", *rejected):
            output = guest.command(f"/data/preview --proof /data/{name}", timeout=90)
            outputs[name] = output
            if name == "preview-proof.pdf":
                pages = re.findall(r"real PDF page=(\d+) size=256x256 rgba-fnv=([0-9a-f]{16})", output)
                assert pages == [("1", "d880d77dddc4264d"),
                                 ("2", "b6d68a8ddd49ee5e")], output
                assert "preview: client:" not in output, output
            else:
                assert rejected[name] in output, output
                assert "preview: client:" in output, output
                assert "sh: exit status 1" in output, output
                assert "real PDF page=" not in output, output
            assert free_pages(guest.command("mem")) == baseline, name
        guest.halt()
    finally:
        (root / "serial.log").write_bytes(guest.transcript)
        guest.close()
    (root / "results.json").write_text(json.dumps({
        "kind": "native CLI core only, not GUI",
        "cpus": args.cpus, "ram_mib": 128,
        "iso_sha256": digest(args.iso), "client_sha256": digest(args.binary),
        "pdf_sha256": hashlib.sha256(pdf).hexdigest(),
        "encrypted_pdf_sha256": digest(fixtures / "encrypted.pdf"),
        "disk_sha256": digest(disk), "stopped": True,
        "exact_reclaim_each_case": True, "outputs": outputs,
    }, indent=2))
    print(root / "results.json")


if __name__ == "__main__":
    main()
