"""Convert the pinned Mozilla roots to immutable DER; never fetch at build time."""
import os
from pathlib import Path
import re
import ssl
import sys

source = Path(sys.argv[1]).read_text()
test_ca = os.environ.get("MINIK_TLS_TEST_CA")
if test_ca:
    # Test builds are visibly distinct and never overwrite the production ISO.
    source += "\n" + Path(test_ca).read_text()
certs = re.findall(r"-----BEGIN CERTIFICATE-----.*?-----END CERTIFICATE-----", source, re.S)
assert certs, "empty trust bundle"
data = bytearray()
for cert in certs:
    der = ssl.PEM_cert_to_DER_cert(cert)
    data.extend(len(der).to_bytes(4, "big"))
    data.extend(der)
Path(sys.argv[2]).write_text(
    "/* Generated from the pinned trust source. */\n"
    f"#define MINIK_TEST_TRUST {int(bool(test_ca))}\n"
    "static const unsigned char roots[] = {\n"
    + "\n".join(",".join(str(b) for b in data[i:i + 32]) + "," for i in range(0, len(data), 32))
    + "\n};\n"
)
