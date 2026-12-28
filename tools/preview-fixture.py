#!/usr/bin/env python3
"""Generate original Minik PDF fixtures, not screenshots or PDF conversions.

Page content and quadrant image: MIT, Copyright 2026 Minik contributors.
Embedded Latin font: modified DejaVu Sans; see preview/assets/NOTICE.
Requires Pillow, fontTools and pypdf to author fixtures, never to view PDFs.
"""
import io
from pathlib import Path
import zlib

from fontTools.ttLib import TTFont
from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "packages/preview/fixtures"
FONT = ROOT / "packages/preview/assets/latin.ttf"


def stream(data, extra=b""):
    return b"<< /Length %d %s >>\nstream\n" % (len(data), extra) + data + b"\nendstream"


def pdf(objects):
    result = bytearray(b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n")
    offsets = [0]
    for number, body in enumerate(objects, 1):
        offsets.append(len(result))
        result += b"%d 0 obj\n" % number + body + b"\nendobj\n"
    start = len(result)
    result += b"xref\n0 %d\n0000000000 65535 f \n" % len(offsets)
    for offset in offsets[1:]:
        result += b"%010d 00000 n \n" % offset
    result += b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (len(offsets), start)
    return bytes(result)


def make(operator=b""):
    font = TTFont(FONT)
    cmap = font.getBestCmap()
    upem = font["head"].unitsPerEm
    widths = [round(font["hmtx"][cmap[code]][0] * 1000 / upem) for code in range(32, 127)]
    image = Image.new("RGB", (32, 24))
    colors = [(240, 20, 20), (20, 220, 20), (20, 20, 240), (240, 220, 20)]
    for y in range(24):
        for x in range(32):
            image.putpixel((x, y), colors[(y >= 12) * 2 + (x >= 16)])
    encoded = io.BytesIO()
    image.save(encoded, format="JPEG", quality=95, subsampling=0)
    content1 = b"1 0 0 rg 16 176 80 40 re f\n0 G 2 w 16 160 m 120 160 l S\n" \
        b"0 g BT /F1 16 Tf 16 120 Td (MINIK PDF PAGE 1) Tj ET\n" + operator
    content2 = b"0 0.75 0 rg 120 176 80 40 re f\n" \
        b"0 0 1 rg 120 128 m 184 128 l 152 160 l h f\n" \
        b"0 g BT /F1 16 Tf 16 104 Td (MINIK PDF PAGE 2) Tj ET\n" \
        b"q 64 0 0 48 16 16 cm /Im1 Do Q\n"
    page = b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 256 256] " \
        b"/Resources << /Font << /F1 3 0 R >> /XObject << /Im1 6 0 R >> >> /Contents %d 0 R >>"
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Count 2 /Kids [7 0 R 9 0 R] >>",
        b"<< /Type /Font /Subtype /TrueType /BaseFont /DejaVuSans /FirstChar 32 /LastChar 126 "
        b"/Widths [" + b" ".join(str(w).encode() for w in widths) +
        b"] /Encoding /WinAnsiEncoding /FontDescriptor 4 0 R >>",
        b"<< /Type /FontDescriptor /FontName /DejaVuSans /Flags 32 /FontBBox [-1021 -463 1793 1232] "
        b"/ItalicAngle 0 /Ascent 928 /Descent -236 /CapHeight 729 /StemV 80 /FontFile2 5 0 R >>",
        stream(zlib.compress(FONT.read_bytes()), b"/Filter /FlateDecode"),
        stream(encoded.getvalue(), b"/Type /XObject /Subtype /Image /Width 32 /Height 24 "
               b"/ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode"),
        page % 8,
        stream(zlib.compress(content1), b"/Filter /FlateDecode"),
        page % 10,
        stream(zlib.compress(content2), b"/Filter /FlateDecode"),
    ]
    return pdf(objects)


def encrypted_fixture(source):
    from pypdf import PdfReader, PdfWriter
    reader = PdfReader(io.BytesIO(source))
    writer = PdfWriter()
    writer.clone_document_from_reader(reader)
    # Public test credentials, not a security recommendation or private data.
    password = "minik-public-fixture"
    writer.encrypt(password, owner_password="minik-public-owner", algorithm="RC4-128")
    output = io.BytesIO()
    writer.write(output)
    result = output.getvalue()
    check = PdfReader(io.BytesIO(result))
    assert check.is_encrypted and check.decrypt(password)
    assert len(check.pages) == len(reader.pages) == 2
    for actual, original in zip(check.pages, reader.pages):
        assert actual.get_contents().get_data() == original.get_contents().get_data()
    return result


if __name__ == "__main__":
    OUT.mkdir(parents=True, exist_ok=True)
    (OUT / "multipage.pdf").write_bytes(make())
    (OUT / "unsupported.pdf").write_bytes(make(b"1 2 3 minikUnknownOperator\n"))
    (OUT / "decode-budget.pdf").write_bytes(make(b"0 g\n" * 100000))
    (OUT / "encrypted.pdf").write_bytes(encrypted_fixture((OUT / "multipage.pdf").read_bytes()))
