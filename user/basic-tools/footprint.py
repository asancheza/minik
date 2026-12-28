#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
"""Strip separate disk distribution copies and verify unchanged static PT_LOAD."""
import json
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
from stage_user import load_image, verify

NAMES = ["cut", "tr", "uniq", "tee", "xargs", "printf", "env", "which", "date", "du", "df"]
source, output = ROOT / "build/basic/bin", ROOT / "build/basic/stripped"
output.mkdir(parents=True, exist_ok=True)
records = []
embedded = {path.stem for path in (ROOT / "user/src/bin").glob("*.rs")}
added = len(embedded.intersection(NAMES))
if added:
    raise ValueError("basic tools must remain outside embedded source discovery")
for name in NAMES:
    original = (source / name).read_bytes()
    subprocess.run(["x86_64-linux-gnu-strip", "--strip-all", "-o",
                    str(output / name), str(source / name)], check=True)
    staged = (output / name).read_bytes()
    verify(original, staged)
    if (source / name).read_bytes() != original:
        raise ValueError(f"debug original changed: {name}")
    entry, segments = load_image(staged)
    pages = set()
    for address, _, _, memsz, flags, _, _ in segments:
        if flags & 3 == 3:
            raise ValueError(f"writable executable segment: {name}")
        if memsz:
            pages.update(range(address // 4096, (address + memsz + 4095) // 4096))
    if len(staged) > 2 * 1024 * 1024 or len(pages) >= 512:
        raise ValueError(f"native file/frame bound exceeded: {name}")
    records.append({"name": name, "debug_bytes": len(original), "disk_bytes": len(staged),
                    "load_pages": len(pages), "entry": entry,
                    "load_bytes": sum(s[3] for s in segments)})
report = {"embedded_nodes_added": added, "binaries": records,
          "total_disk_bytes": sum(r["disk_bytes"] for r in records),
          "note": "PT_LOAD pages only; excludes stacks, dispatch, heap and other owned frames."}
(ROOT / "build/basic/footprints.json").write_text(json.dumps(report, indent=2) + "\n")
for r in records:
    print(f'{r["name"]}: disk={r["disk_bytes"]} debug={r["debug_bytes"]} '
          f'PT_LOAD={r["load_pages"]} pages')
print(f'Total disk bytes={report["total_disk_bytes"]}; embedded nodes added=0')
