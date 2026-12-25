#!/usr/bin/env python3
"""Test-trust generation must retain the complete supplied production bundle."""
import os
from pathlib import Path
import re
import ssl
import subprocess
import sys
import tempfile


with tempfile.TemporaryDirectory(prefix="minik-roots-") as temporary:
    root = Path(temporary)
    production, extra, output = root / "production.pem", root / "extra.pem", root / "roots.h"
    # The converter only frames DER; certificate validation remains the real TLS guest's job.
    original = [b"\x30\x01\x00", b"\x30\x02\x01\x00"]
    addition = b"\x30\x03\x02\x01\x00"
    production.write_text("".join(ssl.DER_cert_to_PEM_cert(der) for der in original))
    extra.write_text(ssl.DER_cert_to_PEM_cert(addition))
    environment = dict(os.environ)
    environment.pop("MINIK_TLS_TEST_CA", None)

    def generate(certificates):
        subprocess.run([sys.executable, str(Path(__file__).resolve().parents[1] / "user/tls/roots.py"),
                        str(production), str(output)], env=environment, check=True)
        header = output.read_text()
        encoded = bytes(map(int, re.findall(r"\d+", header.split("roots[] = {", 1)[1])))
        expected = b"".join(len(der).to_bytes(4, "big") + der for der in certificates)
        assert encoded == expected, "test trust discarded or changed production roots"
        return header

    assert "MINIK_TEST_TRUST 0" in generate(original)
    environment["MINIK_TLS_TEST_CA"] = str(extra)
    assert "MINIK_TEST_TRUST 1" in generate(original + [addition])
print("PASS TLS test CA is additive; production roots retained")
