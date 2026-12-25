#!/usr/bin/env python3
"""Actual portable MbedTLS/bridge host checks, explicitly not native transport."""
import hashlib
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
with tempfile.TemporaryDirectory(prefix="pkg-tls-budget-") as directory:
    work = Path(directory)
    subprocess.run(["python3", str(ROOT / "user/tls/roots.py"),
                    "/opt/certifi/certifi/cacert.pem", str(work / "roots.h")], check=True)
    executable = work / "checks"
    subprocess.run(["gcc", "-std=c11", "-O2", "-ffunction-sections", "-fdata-sections",
                    "-Wl,--gc-sections", f"-I{work}", f"-I{ROOT / 'user/tls'}",
                    "-I/opt/mbedtls/include", "-I/opt/mbedtls/library",
                    '-DMBEDTLS_CONFIG_FILE="config.h"', "-D_DEFAULT_SOURCE",
                    str(ROOT / "tools/pkg-tls-budget-host.c"),
                    "/opt/mbedtls/library/sha256.c",
                    "/opt/mbedtls/library/platform_util.c", "-o", str(executable)],
                   check=True)
    payload = ROOT / "build/ports-jq/jq"
    output = subprocess.check_output([str(executable), str(payload)], text=True).strip()
    assert output == hashlib.sha256(payload.read_bytes()).hexdigest(), output
print("PASS host actual TLS budget/receive rejection and incremental SHA of real jq; no guest claim")
