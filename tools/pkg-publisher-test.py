#!/usr/bin/env python3
"""Disposable-key offline publisher contract tests (never reads production keys)."""
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from types import SimpleNamespace

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("publisher", ROOT / "tools/pkg-repository.py")
publisher = importlib.util.module_from_spec(spec)
spec.loader.exec_module(publisher)


class Publisher(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory(prefix="minik-pkg-test-")
        self.root = Path(self.temporary.name)
        publisher.init(SimpleNamespace(directory=self.root / "private"))
        self.key = self.root / "private/publisher.pem"
        self.public = self.root / "private/publisher.der"
        source = self.root / "app.s"
        source.write_text(".global _start\n.text\n_start:\nmov $3,%rax\nint $0x80\n"
                          ".section .rodata\n.byte 1\n.data\n.byte 1\n")
        subprocess.run(["x86_64-linux-gnu-as", "--64", "-o", str(self.root / "app.o"), str(source)], check=True)
        subprocess.run(["x86_64-linux-gnu-ld", "-T", str(ROOT / "user/linker.ld"), "-o",
                        str(self.root / "app"), str(self.root / "app.o")], check=True)
        (self.root / "LICENSE").write_text("Disposable test fixture, CC0\n")
        self.manifest = self.root / "manifest.json"
        self.package = dict(name="fixture", version="1.0.0", elf="app", license="LICENSE")
        self.save()

    def tearDown(self):
        self.temporary.cleanup()

    def save(self):
        self.manifest.write_text(json.dumps([self.package]))

    def args(self, output="public"):
        return SimpleNamespace(key=self.key, public_key=self.public, manifest=self.manifest,
                               output=self.root / output, strip="x86_64-linux-gnu-strip", serial=7, days=30)

    def test_build_preserves_original_and_signs_exact_public_bytes(self):
        before = (self.root / "app").read_bytes()
        publisher.build(self.args())
        self.assertEqual((self.root / "app").read_bytes(), before)
        catalog = json.loads((self.root / "public/catalog.json").read_bytes())
        artifact = self.root / "public" / catalog["packages"][0]["path"]
        self.assertEqual(catalog["packages"][0]["sha256"], hashlib.sha256(artifact.read_bytes()).hexdigest())
        self.assertFalse(any(b"PRIVATE KEY" in p.read_bytes() for p in (self.root / "public").iterdir()))
        with self.assertRaises(FileExistsError):
            publisher.build(self.args())
        with self.assertRaises(FileExistsError):
            publisher.init(SimpleNamespace(directory=self.root / "private"))

    def test_private_input_aliases_rejected_before_output_created(self):
        aliases = [
            "private/publisher.pem",
            "private/publisher.der",
            "alias.pem",
            "hardlink.pem",
        ]
        (self.root / "alias.pem").symlink_to(self.key)
        os.link(self.key, self.root / "hardlink.pem")
        for field in ("elf", "license"):
            original = self.package[field]
            for alias in aliases:
                self.package[field] = alias
                self.save()
                with self.assertRaises(ValueError):
                    publisher.build(self.args())
                self.assertFalse((self.root / "public").exists())
            self.package[field] = original

    def test_notices_preserved_and_private_notices_excluded(self):
        notice = self.root / "UPSTREAM-NOTICE.txt"
        notice.write_text("Retain this upstream notice\n")
        args = self.args()
        args.notice = [notice]
        publisher.build(args)
        self.assertEqual((self.root / "public/notices" / notice.name).read_bytes(), notice.read_bytes())
        args = self.args("bad-public")
        args.notice = [self.key]
        with self.assertRaises(ValueError):
            publisher.build(args)
        self.assertFalse((self.root / "bad-public").exists())

    def test_private_permissions_and_manifest_rejected(self):
        os.chmod(self.key, 0o644)
        with self.assertRaises(ValueError):
            publisher.build(self.args())
        os.chmod(self.key, 0o600)
        for name in ("../oops", "UPPER", "a" * 25, ""):
            self.package["name"] = name
            self.save()
            with self.assertRaises(ValueError):
                publisher.build(self.args())

    def test_signed_format2_dependencies_and_invalid_graphs(self):
        base = dict(self.package, name="base")
        self.package["depends"] = [dict(name="base", version="1.0.0")]
        self.manifest.write_text(json.dumps([self.package, base]))
        publisher.build(self.args())
        catalog = json.loads((self.root / "public/catalog.json").read_bytes())
        self.assertEqual(catalog["format"], 2)
        self.assertEqual(catalog["packages"][1]["depends"], self.package["depends"])
        self.assertEqual(catalog["packages"][0]["depends"], [])
        for deps in [
            [dict(name="missing", version="1.0.0")],
            [dict(name="base", version="2.0.0")],
            [dict(name="fixture", version="1.0.0")],
            [dict(name="base", version="1.0.0")] * 5,
            [dict(name="base", version="1.0.0", hook="no")],
        ]:
            self.package["depends"] = deps
            self.manifest.write_text(json.dumps([self.package, base]))
            with self.assertRaises(ValueError):
                publisher.build(self.args("invalid"))
            self.assertFalse((self.root / "invalid").exists())

    def test_existing_public_signature_and_all_payloads(self):
        repository = ROOT / "docs/pkg"
        public = self.root / "production-public.pem"
        publisher.run("openssl", "pkey", "-pubin", "-inform", "DER", "-in",
                      str(ROOT / "packages/pkg/trust/publisher.der"), "-out", str(public))
        publisher.run("openssl", "dgst", "-sha256", "-verify", str(public), "-signature",
                      str(repository / "catalog.sig"), str(repository / "catalog.json"))
        catalog = json.loads((repository / "catalog.json").read_bytes())
        self.assertEqual(catalog["format"], 1)
        versions = {name: "0.1.0" for name in (
            "edit", "calc", "less", "sysmon", "httpd", "json", "notes",
            "mdview", "2048", "tetris", "sudoku", "c-wc", "c-sort")}
        versions.update(jq="1.8.2", kilo="0.0.1", nano="9.4.0")
        self.assertEqual(len(catalog["packages"]), 16)
        self.assertEqual({package["name"]: package["version"]
                          for package in catalog["packages"]}, versions)
        for package in catalog["packages"]:
            data = (repository / package["path"]).read_bytes()
            self.assertEqual(package["size"], len(data))
            self.assertEqual(package["sha256"], hashlib.sha256(data).hexdigest())
            publisher.elf(data)


if __name__ == "__main__":
    unittest.main()
