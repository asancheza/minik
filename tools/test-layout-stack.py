#!/usr/bin/env python3
"""Check native x86-64 layout frames from demangled objdump output; no guest run."""
import argparse
import re
from pathlib import Path


def native_frames(text):
    result = {}
    functions = re.findall(
        r"^[0-9a-f]+ <([^\n]+)>:\n(.*?)(?=\n[0-9a-f]+ <|\Z)",
        text, re.M | re.S,
    )
    for name, body in functions:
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
        result[name] = max(result.get(name, 0), allocated + saved)
    return result


def frames(text):
    return {
        name.split(">::")[-1]: size
        for name, size in native_frames(text).items()
        if "minik_apps::engine::" in name
    }


def check_network(text, label, middle):
    measured = native_frames(text)
    chain = (
        "minikwm::run",
        "minikwm::browser::Browser::key",
        "minikwm::browser::Browser::navigate",
        "minikwm::browser::Browser::load",
        *middle,
        "minik_user::http::fetch_with",
        "minik_user::dns::resolve",
        "minik_user::dns::resolve_at",
        "minik_user::dns::response",
    )
    missing = set(chain) - measured.keys()
    if missing:
        raise ValueError(f"missing {label}/DNS native frames: {sorted(missing)}")
    # Include return addresses and space for dispatch/runtime wrappers. Decoder
    # and URL-resolution scratch must not be retained across this network chain.
    used = sum(measured[name] for name in chain) + len(chain) * 8 + 2048
    if used > 64 * 1024:
        raise ValueError(f"{label}/DNS navigation chain: {used} > {64 * 1024} bytes")
    print(f"{label}/DNS navigation chain plus runtime: {used}/{64 * 1024} bytes")
    for name in chain:
        print(f"{name}: {measured[name]} bytes including saved registers")


def check_font_network(text):
    check_network(text, "font", (
        "minikwm::browser::Browser::relayout",
        "minikwm::browser::Browser::load_visible_fonts",
        "minikwm::browser::fonts::rich::Cache::load",
        "minikwm::browser::fonts::rich::Cache::load_source",
        "minik_user::http::Client::get_resource",
    ))
    measured = native_frames(text)
    for name, limit in (
        ("<minikwm::browser::fonts::rich::Cache as minik_apps::engine::layout::TextMetrics>::advance_fixed", 1024),
        ("<minikwm::browser::fonts::rich::Cache as minik_apps::engine::layout::TextMetrics>::height_fixed", 1024),
        ("minikwm::browser::fonts::rich::Cache::draw", 1536),
        ("minikwm::browser::fonts::rich::Cache::ink_band", 1536),
        ("minik_apps::font::Font::set_design_at", 1536),
        ("minik_apps::font::Font::rasterize_at", 1536),
        ("minik_apps::font::raster_sample", 6144),
    ):
        if name not in measured:
            raise ValueError(f"missing native font metric frame: {name}")
        if measured[name] > limit:
            raise ValueError(f"font metric frame {name}: {measured[name]} > {limit} bytes")
        print(f"{name}: {measured[name]}/{limit} bytes")


def check_module_network(text):
    check_network(text, "module", (
        "minikwm::browser::Browser::load_module",
        "minikwm::browser::Browser::fetch_module",
        "minik_user::http::Client::get",
    ))


def check(text):
    measured = frames(text)
    required = (
        "layout_node", "layout_node_contents", "layout_flex", "layout_grid",
        "flex_measure", "prepare_regular", "layout_positioned_tree",
        "positioned_contents", "positioned_children",
        "inline_block_width",
        "compute_node", "compute_style",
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
    inline_block = normal + measured["inline_block_width"] + measured["flex_measure"] + 16
    css = measured["compute_node"] + measured["compute_style"] + measured.get("declarations", 0) + 24
    positioned = (
        measured["layout_positioned_tree"] + measured["positioned_children"]
        + measured.get("layout_positioned_tree::{{closure}}", 0) + 24
    )
    temporary = max(
        measured["prepare_regular"], measured["positioned_contents"],
        measured["layout_flex"] + measured["flex_measure"] + 16,
        measured["layout_grid"] + measured["flex_measure"] + 16,
        measured["inline_block_width"] + measured["flex_measure"] + 16,
    )
    worst = 32 * max(normal, positioned) + temporary + 16 * 1024
    for label, used, limit in (
        ("normal guard", normal, 1920), ("Flex guard", flex, 3584),
        ("Grid guard", grid, 3584), ("positioned guard", positioned, 1536),
        ("inline-block guard", inline_block, 1920),
        ("nonrecursive CSS computation guard", css, 3584),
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
    parser.add_argument("--font-network", action="store_true",
                        help="Also guard the rich browser's retained font/DNS navigation chain")
    parser.add_argument("--module-network", action="store_true",
                        help="Also guard the browser's retained module/DNS navigation chain")
    arguments = parser.parse_args()
    try:
        text = arguments.disassembly.read_text()
        check(text)
        if arguments.font_network:
            check_font_network(text)
        if arguments.module_network:
            check_module_network(text)
    except ValueError as error:
        parser.exit(1, f"layout stack regression: {error}\n")
