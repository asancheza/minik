#!/usr/bin/env python3
"""Check native x86-64 layout frames from demangled objdump output; no guest run."""
import argparse
import re
from pathlib import Path


def frames(text):
    result = {}
    functions = re.findall(
        r"^[0-9a-f]+ <([^\n]+)>:\n(.*?)(?=\n[0-9a-f]+ <|\Z)",
        text, re.M | re.S,
    )
    for name, body in functions:
        if "minik_apps::engine::" not in name:
            continue
        prologue = []
        for line in body.splitlines():
            if re.search(r"\b(call|j[a-z]+|ret)\b", line):
                break
            prologue.append(line)
        allocated = sum(
            int(value, 16)
            for line in prologue
            for value in re.findall(r"sub\s+\$0x([0-9a-f]+),%rsp", line)
        )
        saved = sum(bool(re.search(r"\bpush\b", line)) for line in prologue) * 8
        result[name.split(">::")[-1]] = allocated + saved
    return result


def check(text):
    measured = frames(text)
    required = (
        "layout_node", "layout_node_contents", "layout_flex", "layout_grid",
        "flex_measure", "prepare_regular", "layout_positioned_tree",
        "positioned_contents", "positioned_children",
    )
    essential = {"layout_node", "layout_node_contents", "layout_flex", "flex_measure"}
    missing = essential - measured.keys()
    if missing:
        raise ValueError(f"missing native frames: {sorted(missing)}")
    normal = measured["layout_node"] + measured["layout_node_contents"] + 16
    baseline_chain = (
        32 * normal + measured["layout_flex"] + measured["flex_measure"]
        + 16 + 16 * 1024
    )
    if baseline_chain > 64 * 1024:
        raise ValueError(
            f"32-level normal chain plus Flex measurement/runtime: "
            f"{baseline_chain} > {64 * 1024} bytes"
        )
    missing = set(required) - measured.keys()
    if missing:
        raise ValueError(f"missing native frames: {sorted(missing)}")
    flex = normal + measured["layout_flex"] + measured["flex_measure"] + 16
    grid = normal + measured["layout_grid"] + measured["flex_measure"] + 16
    positioned = (
        measured["layout_positioned_tree"] + measured["positioned_children"]
        + measured.get("layout_positioned_tree::{{closure}}", 0) + 24
    )
    temporary = max(
        measured["prepare_regular"], measured["positioned_contents"],
        measured["layout_flex"] + measured["flex_measure"] + 16,
        measured["layout_grid"] + measured["flex_measure"] + 16,
    )
    worst = 32 * max(normal, positioned) + temporary + 16 * 1024
    for label, used, limit in (
        ("normal guard", normal, 1920), ("Flex guard", flex, 3584),
        ("Grid guard", grid, 3584), ("positioned guard", positioned, 1536),
        ("32-level chain plus temporary work and runtime", worst, 64 * 1024),
    ):
        if used > limit:
            raise ValueError(f"{label}: {used} > {limit} bytes")
        print(f"{label}: {used}/{limit} bytes")
    for name in required:
        print(f"{name}: {measured[name]} bytes including saved registers")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("disassembly", type=Path)
    arguments = parser.parse_args()
    try:
        check(arguments.disassembly.read_text())
    except ValueError as error:
        parser.exit(1, f"layout stack regression: {error}\n")
