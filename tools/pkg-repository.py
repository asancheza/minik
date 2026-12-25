#!/usr/bin/env python3
"""Offline Minik publisher. Private keys never enter the output repository."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import stat
import subprocess
import tempfile
import time

NAME = re.compile(r"[a-z0-9][a-z0-9-]{0,23}\Z")
VERSION = re.compile(r"(0|[1-9][0-9]{0,5})\.(0|[1-9][0-9]{0,5})\.(0|[1-9][0-9]{0,5})\Z")
MAX_ARTIFACT = 256 * 1024
MAX_CATALOG = 16 * 1024
MAX_DEPENDENCIES = 4


def dependencies(packages):
    versions = {p["name"]: p["version"] for p in packages}
    for package in packages:
        deps = package.get("depends", [])
        if not isinstance(deps, list) or len(deps) > MAX_DEPENDENCIES:
            raise ValueError("depends must be an array of at most 4 exact requirements")
        seen = set()
        for dep in deps:
            if (not isinstance(dep, dict) or set(dep) != {"name", "version"}
                    or not isinstance(dep["name"], str) or not NAME.fullmatch(dep["name"])
                    or not isinstance(dep["version"], str) or not VERSION.fullmatch(dep["version"])
                    or dep["name"] in seen):
                raise ValueError("invalid/duplicate dependency")
            seen.add(dep["name"])
            if versions.get(dep["name"]) != dep["version"]:
                raise ValueError("unknown dependency or exact version conflict")
    colors = {}
    by_name = {p["name"]: p for p in packages}

    def visit(name):
        if colors.get(name) == 1:
            raise ValueError("dependency cycle")
        if colors.get(name) == 2:
            return
        colors[name] = 1
        for dep in by_name[name].get("depends", []):
            visit(dep["name"])
        colors[name] = 2
    for name in sorted(by_name):
        visit(name)


def run(*args):
    subprocess.run(args, check=True, stdout=subprocess.DEVNULL)


def private_key(path):
    path = Path(path).expanduser().absolute()
    info = path.lstat()
    if not stat.S_ISREG(info.st_mode) or info.st_mode & 0o077:
        raise ValueError("private key must be a regular, non-symlink file with mode 0600")
    if path.parent.stat().st_mode & 0o077:
        raise ValueError("private key directory must have mode 0700")
    return path.resolve(strict=True)


def public_der(key, output):
    run("openssl", "pkey", "-in", str(key), "-pubout", "-outform", "DER", "-out", str(output))
    data = output.read_bytes()
    # OpenSSL's canonical SubjectPublicKeyInfo for id-ecPublicKey / prime256v1.
    prefix = bytes.fromhex("3059301306072a8648ce3d020106082a8648ce3d03010703420004")
    if len(data) != 91 or not data.startswith(prefix):
        raise ValueError("publisher key must be P-256")
    return data


def init(args):
    directory = Path(args.directory).expanduser().absolute()
    directory.mkdir(mode=0o700, parents=True, exist_ok=False)
    if directory.stat().st_mode & 0o077:
        raise ValueError("publisher directory is not private")
    key = directory / "publisher.pem"
    fd = os.open(key, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    os.close(fd)
    run("openssl", "genpkey", "-algorithm", "EC", "-pkeyopt", "ec_paramgen_curve:P-256",
        "-out", str(key))
    os.chmod(key, 0o600)
    public = directory / "publisher.der"
    data = public_der(key, public)
    print(f"Publisher initialized; PUBLIC key: {public}")
    print(f"Public key SHA-256: {hashlib.sha256(data).hexdigest()}")


def elf(data):
    import struct
    if len(data) < 64 or data[:7] != b"\x7fELF\x02\x01\x01":
        raise ValueError("not a native ELF64 little-endian executable")
    if struct.unpack_from("<HHI", data, 16) != (2, 62, 1):
        raise ValueError("ELF must be static x86_64 ET_EXEC")
    entry, phoff = struct.unpack_from("<QQ", data, 24)
    ehsize, phsize, count = struct.unpack_from("<HHH", data, 52)
    if ehsize != 64 or phsize != 56 or not 1 <= count <= 16 or phoff + count * 56 > len(data):
        raise ValueError("invalid ELF program headers")
    executable = False
    ranges = []
    pages = 0
    for index in range(count):
        kind, flags, offset, address, _, filesz, memsz, align = struct.unpack_from(
            "<IIQQQQQQ", data, phoff + index * 56)
        if kind in (2, 3):
            raise ValueError("dynamic ELF is not supported")
        if kind != 1:
            continue
        if (filesz > memsz or offset + filesz > len(data) or address < 0x400000
                or address + memsz > 0x1000000 or flags & ~7
                or flags & 3 == 3 or align not in (0, 1, 4096)
                or (align > 1 and address % align != offset % align)):
            raise ValueError("invalid ELF load segment")
        if not memsz:
            continue
        low, high = address // 4096, (address + memsz + 4095) // 4096
        if any(low < end and start < high for start, end in ranges):
            raise ValueError("overlapping ELF load pages")
        ranges.append((low, high))
        pages += high - low
        executable |= bool(flags & 1 and address <= entry < address + filesz)
    if not executable or pages > 480:
        raise ValueError("ELF entry or memory budget is invalid")


def build(args):
    key = private_key(args.key)
    manifest_path = Path(args.manifest).resolve(strict=True)
    spec = json.loads(manifest_path.read_text(), object_pairs_hook=unique)
    if not isinstance(spec, list) or not 1 <= len(spec) <= 16:
        raise ValueError("manifest must be an array of 1..16 packages")
    inputs = []
    notices = [Path(path).resolve(strict=True) for path in getattr(args, "notice", [])]
    if len(notices) > 16 or len({p.name for p in notices}) != len(notices):
        raise ValueError("too many or duplicate notice filenames")
    for path in notices:
        if (not path.is_file() or path.stat().st_size > 65536
                or key.parent in path.parents or path.samefile(key)
                or not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9._-]{0,80}", path.name)):
            raise ValueError("invalid or private publisher notice input")
    names = set()
    for package in spec:
        if (not isinstance(package, dict)
                or set(package) not in ({"name", "version", "elf", "license"},
                                       {"name", "version", "elf", "license", "depends"})):
            raise ValueError("manifest entries require name, version, elf, license; optional depends")
        if not all(isinstance(package[field], str) for field in ("name", "version", "elf", "license")):
            raise ValueError("manifest fields must be strings")
        name, version = package["name"], package["version"]
        if not NAME.fullmatch(name) or not VERSION.fullmatch(version) or name in names:
            raise ValueError("invalid/duplicate package name or version")
        names.add(name)
        source = (manifest_path.parent / package["elf"]).resolve(strict=True)
        license_path = (manifest_path.parent / package["license"]).resolve(strict=True)
        for path in (manifest_path, source, license_path):
            if (not path.is_file() or path == key.parent or key.parent in path.parents
                    or path.samefile(key)):
                raise ValueError("publisher private storage must never be a package input")
        if license_path.stat().st_size > 65536:
            raise ValueError("oversized license")
        inputs.append((package, source, license_path))
    dependencies(spec)
    format_version = 2 if any("depends" in package for package in spec) else 1
    output = Path(args.output).resolve()
    # Never publish a private-key ancestor, source directory, or existing output.
    if output == key.parent or output in key.parents or key.parent in output.parents:
        raise ValueError("output must be separate from private publisher storage")
    output.mkdir(parents=True, exist_ok=False)
    packages = []
    try:
        with tempfile.TemporaryDirectory(prefix="minik-publish-") as work:
            public = Path(work) / "publisher.der"
            der = public_der(key, public)
            pinned = Path(args.public_key).resolve(strict=True).read_bytes()
            if pinned != der:
                raise ValueError("signing key does not match pinned public key")
            if notices:
                (output / "notices").mkdir()
                for path in notices:
                    shutil.copyfile(path, output / "notices" / path.name)
            for package, source, license_path in inputs:
                name, version = package["name"], package["version"]
                artifact = f"{name}-{version}.elf"
                destination = output / artifact
                shutil.copyfile(source, destination)
                run(args.strip, "--strip-debug", "--strip-unneeded", str(destination))
                data = destination.read_bytes()
                if not 64 <= len(data) <= MAX_ARTIFACT:
                    raise ValueError(f"{name}: stripped ELF exceeds 256 KiB package limit")
                elf(data)
                shutil.copyfile(license_path, output / f"{name}-LICENSE.txt")
                packages.append(dict(name=name, version=version, path=artifact,
                                     size=len(data), sha256=hashlib.sha256(data).hexdigest()))
                if format_version == 2:
                    packages[-1]["depends"] = package.get("depends", [])
            now = int(time.time())
            serial = args.serial if args.serial is not None else now
            if not 1 <= serial <= (1 << 53) or not 1 <= args.days <= 90:
                raise ValueError("serial/days out of range")
            catalog = dict(format=format_version, arch="x86_64", abi=1, serial=serial,
                           expires=now + args.days * 86400,
                           packages=sorted(packages, key=lambda p: p["name"]))
            data = (json.dumps(catalog, separators=(",", ":"), ensure_ascii=True) + "\n").encode()
            if len(data) > MAX_CATALOG:
                raise ValueError("catalog exceeds 16 KiB")
            (output / "catalog.json").write_bytes(data)
            run("openssl", "dgst", "-sha256", "-sign", str(key), "-out",
                str(output / "catalog.sig"), str(output / "catalog.json"))
            pem = Path(work) / "publisher.pem"
            run("openssl", "pkey", "-pubin", "-inform", "DER", "-in", str(public),
                "-out", str(pem))
            run("openssl", "dgst", "-sha256", "-verify", str(pem), "-signature",
                str(output / "catalog.sig"), str(output / "catalog.json"))
            (output / "publisher.der").write_bytes(der)
        print(f"Signed {len(packages)} packages in {output}; publish this directory over HTTPS.")
    except BaseException:
        # Leave failed output for inspection; it is never a successful release.
        print(f"FAILED: do not publish incomplete output {output}", file=__import__("sys").stderr)
        raise


def unique(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError("duplicate manifest key")
        result[key] = value
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    command = commands.add_parser("init", help="create a NEW exclusive private publisher directory")
    command.add_argument("directory")
    command.set_defaults(function=init)
    command = commands.add_parser("build", help="strip copies, validate, hash, and sign offline")
    command.add_argument("--key", required=True)
    command.add_argument("--public-key", required=True, help="pinned production DER public key")
    command.add_argument("--manifest", required=True)
    command.add_argument("--output", required=True, help="new directory, never overwritten")
    command.add_argument("--strip", default="x86_64-linux-gnu-strip")
    command.add_argument("--serial", type=int)
    command.add_argument("--days", type=int, default=30)
    command.add_argument("--notice", action="append", default=[],
                         help="additional existing license/notice copied under notices/ (repeatable)")
    command.set_defaults(function=build)
    args = parser.parse_args()
    try:
        args.function(args)
    except (ValueError, OSError, subprocess.CalledProcessError) as error:
        parser.exit(1, f"pkg publisher: {error}\n")


if __name__ == "__main__":
    main()
