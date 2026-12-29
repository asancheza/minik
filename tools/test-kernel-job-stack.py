#!/usr/bin/env python3
"""Guard native kernel job construction/poll stack separation, without booting.

Inputs are GNU objdump -Cd --no-show-raw-insn and readelf --debug-dump=frames -W.
CFI/prologue bounds are static frame measurements, not runtime watermarks.
"""
import argparse
from pathlib import Path
import re
import runpy


def check(disassembly, frames):
    functions = re.findall(
        r"^([0-9a-f]+) <([^\n]+)>:\n(.*?)(?=\n[0-9a-f]+ <|\Z)",
        disassembly, re.M | re.S,
    )
    linked_fdes = [
        (int(start, 16), body)
        for start, _, body in re.findall(
            r"FDE[^\n]*pc=([0-9a-f]+)\.\.([0-9a-f]+)\n"
            r"(.*?)(?=\n[0-9a-f]+ [0-9a-f]+|\Z)", frames, re.S)
        if int(start, 16) != 0
    ]
    fdes = dict(linked_fdes)
    if len(fdes) != len(linked_fdes):
        raise ValueError("ambiguous linked CFI addresses")
    native_frames = runpy.run_path(str(Path(__file__).with_name("test-layout-stack.py")))["native_frames"]
    prologues = native_frames(disassembly)

    def function(name):
        found = [(int(address, 16), body) for address, symbol, body in functions if symbol == name]
        if len(found) != 1:
            raise ValueError(f"expected one native {name}, found {len(found)}")
        address, body = found[0]
        if address not in fdes:
            raise ValueError(f"missing CFI for {name}")
        cfi = fdes[address]
        if re.search(r"DW_CFA_def_cfa(?!_offset:)", cfi):
            raise ValueError(f"unsupported non-RSP CFI in {name}")
        cfa = max([8] + [int(value) for value in re.findall(r"DW_CFA_def_cfa_offset: (\d+)", cfi)])
        if cfa != prologues[name] + 8:
            raise ValueError(f"CFI/prologue disagreement for {name}: {cfa}/{prologues[name]}")
        return address, body, cfa

    schedule_name = "minik_kernel::process::schedule"
    _, schedule, schedule_cfa = function(schedule_name)
    if schedule_cfa > 2048:
        raise ValueError(f"schedule CFA {schedule_cfa} > 2048 bytes")
    constructor_name = "minik_kernel::process::install_job"
    constructor_address, constructor, constructor_cfa = function(constructor_name)
    calls = re.findall(
        r"^\s*([0-9a-f]+):\s+call\s+([0-9a-f]+)\s+"
        r"<minik_kernel::process::install_job>", schedule, re.M)
    if len(calls) != 1 or int(calls[0][1], 16) != constructor_address:
        raise ValueError("schedule must call one separate native job constructor")
    call_address = int(calls[0][0], 16)
    indirect = [int(value, 16) for value in re.findall(
        r"^\s*([0-9a-f]+):\s+call\s+\*", schedule, re.M)]
    if not indirect or min(indirect) <= call_address:
        raise ValueError("expected inlined slot polling after the constructor call returns")
    if not re.search(r"\bret\b", constructor):
        raise ValueError("constructor has no native return")
    if "<minik_kernel::jobs::poll" in constructor:
        raise ValueError("constructor must not call the job poller")
    return {
        "schedule_cfa": schedule_cfa,
        "schedule_prologue_without_return_address": prologues[schedule_name],
        "constructor_cfa": constructor_cfa,
        "constructor_call": hex(call_address),
        "first_indirect_poll_call": hex(min(indirect)),
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--disassembly", type=Path, required=True)
    parser.add_argument("--frames", type=Path, required=True)
    args = parser.parse_args()
    try:
        result = check(args.disassembly.read_text(), args.frames.read_text())
    except ValueError as error:
        parser.exit(1, f"kernel job stack regression: {error}\n")
    print(result)
    print("Native construction/poll separation checked; no guest or runtime watermark claim.")
