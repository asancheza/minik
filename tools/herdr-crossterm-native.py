#!/usr/bin/env python3
"""Verify original crossterm's native backend on real PTYs in private Minik guests."""
import argparse
import hashlib
import json
from pathlib import Path
import runpy
import shutil
import subprocess

from smoke import Minik, ROOT, contains, free_pages


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, default=ROOT / "build/herdr-crossterm-native-proof")
    parser.add_argument("--binary", choices=("crossterm-probe", "portable-probe", "interprocess-probe", "tui-bridge-probe", "tui-ghostty-probe", "private-profile-probe"), default="crossterm-probe")
    parser.add_argument("--large", action="store_true", help="Explicitly select the frozen pre-load 2048-page profile")
    parser.add_argument("--iso", type=Path, default=ROOT / "build/herdr-self-runtime-source/build/large-runtime.iso")
    parser.add_argument("--runtime-library", type=Path,
                        help="Record and verify the actual linked native allocator archive")
    args = parser.parse_args()
    output = args.out.resolve()
    if not output.is_relative_to(ROOT / "build"):
        raise ValueError("proof output must remain in the private build directory")
    output.mkdir(exist_ok=False)
    binary = output / args.binary
    subprocess.run(["x86_64-linux-gnu-objcopy", "--strip-all",
                    str(ROOT / f"build/herdr-crossterm-probe-target/x86_64-minik/release/{args.binary}"),
                    str(binary)], check=True)
    iso = args.iso.resolve()
    if not iso.is_relative_to(ROOT / "build"):
        raise ValueError("use an isolated ISO under the private build directory")
    iso_digest = digest(iso)
    library = args.runtime_library.resolve() if args.runtime_library else None
    if library is not None and not library.is_relative_to(ROOT / "build"):
        raise ValueError("use an isolated runtime archive")
    library_digest = digest(library) if library is not None else None
    source = ROOT / "build/herdr-core-large-source-v4.img"
    source_digest = digest(source)
    upgrade = runpy.run_path(str(ROOT / "tools/upgrade-image.py"))["upgrade"]
    seed = output / "seed.img"
    upgrade(source, seed, 5, [f"/data/{args.binary}={binary}"])
    results = []
    for cpus in (2, 4):
        disk = output / f"private-{cpus}.img"
        shutil.copyfile(seed, disk)
        guest = Minik(iso=iso, disk=disk, cpus=cpus, network=False)
        try:
            guest.until("minik> ", timeout=120)
            baseline = free_pages(guest.command("mem"))
            for _ in range(2):
                command = f"/data/{args.binary}"
                if args.large:
                    command = f"control profile large {command}"
                response = guest.command(command, timeout=120)
                markers = {
                    "crossterm-probe": "MINIK_CROSSTERM_PASS real_pty raw_restore split_utf8_arrow ctrl_escape resize cursor keyboard timeout",
                    "portable-probe": "MINIK_PORTABLE_PTY_PASS actual_child argv_env_cwd live_resize nonblocking_status cached_wait clone_hup kill_escalation writer_eof rollback exact_fds",
                    "interprocess-probe": "MINIK_INTERPROCESS_PASS named_stream real_credentials nonblocking timeout clones split_reunite burst eof stale_rebind pipes int_hup_term exact_fds",
                    "tui-bridge-probe": "MINIK_TUI_BRIDGE_PASS actual_streams wake_before_wait writer_timeout retained_identity protected_config clocks futex typed_signals exact_fds",
                    "tui-ghostty-probe": "MINIK_TUI_GHOSTTY_PASS original_terminal real_cells inline_rgba retransmission generation actual_allocator",
                    "private-profile-probe": "MINIK_PRIVATE_PROFILE_PASS explicit_context setters noinherit conflicting_profiles real_quota",
                }
                marker = markers[args.binary]
                contains(response, marker)
                if args.binary == "private-profile-probe":
                    contains(response, "MINIK_NATIVE_REALLOC_PASS inplace_shrink aligned_grow preserved_contents")
                    contains(response, "MINIK_PRIVATE_HEAP512_PASS real4096 cap512 legacy384 tail508_to512 lowered_quota failure_atomic")
                    contains(response, "MINIK_PRIVATE_OOM_REPORT_PASS no_stdio_allocation full_log normal127")
                assert "sh: exit status" not in response, response
                if args.large:
                    contains(response, "profile: wait kind=0 status=0 detail=0")
                assert free_pages(guest.command("mem")) == baseline
            guest.halt()
            results.append({"cpus": cpus, "guest_mib": 128, "cycles": 2,
                            "free_pages_before_after": baseline})
        finally:
            (output / f"serial-{cpus}.log").write_bytes(guest.transcript)
            guest.close()
    assert digest(source) == source_digest
    assert digest(iso) == iso_digest
    if library is not None:
        assert digest(library) == library_digest
    backends = {"crossterm-probe": "crossterm", "portable-probe": "portable_pty", "interprocess-probe": "interprocess", "tui-bridge-probe": "tui_platform", "tui-ghostty-probe": "ghostty_io", "private-profile-probe": "native"}
    result = {"result": "PASS", "elf_bytes": binary.stat().st_size, "elf_sha256": digest(binary),
              "iso_sha256": digest(iso), "source_sha256": source_digest,
              "backend_sha256": digest(ROOT / f"ports/herdr-native/{backends[args.binary]}.rs"),
              "binary": args.binary, "results": results,
              "profile": "explicit-large2048" if args.large else "default-light512",
              "scope": "native terminal dependencies/platform fixtures, not executing Herdr TUI"}
    inputs = ["tools/herdr-crossterm-native.py", f"ports/herdr-native/{backends[args.binary]}.rs", "ports/herdr-native/native.rs",
              f"ports/herdr-native/{args.binary.replace('-probe', '').replace('-', '_')}_probe.rs"]
    if args.binary in ("interprocess-probe", "tui-bridge-probe"):
        inputs.extend(["ports/herdr-native/ctrlc.rs", "ports/herdr-native/endpoint.rs",
                       "ports/herdr-native/files.rs", "tools/herdr_interprocess_stage.py"])
    if args.binary == "tui-bridge-probe":
        inputs.extend(["ports/herdr-native/ghostty_io.rs", "ports/herdr-native/observation.rs",
                       "ports/herdr-native/interprocess.rs"])
    if args.binary == "tui-ghostty-probe":
        inputs.extend(["ports/herdr-native/ghostty_allocator.rs", "ports/herdr-native/observation.rs",
                       "ports/herdr-native/ghostty_tiny_io.zig", "tools/herdr_tui_ghostty_stage.py",
                       "tools/herdr_tui_platform_stage.py", "tools/prepare-herdr-tui.py"])
    if args.binary == "private-profile-probe":
        inputs.extend(["ports/rust-std/prepare.py", "ports/rust-std/src/process.rs",
                       "ports/rust-std/src/alloc.rs", "user/c/memory.c",
                       "tools/prepare-herdr-tui.py"])
    result["source_inputs_sha256"] = {path: digest(ROOT / path) for path in inputs}
    if library is not None:
        result["link_inputs_sha256"] = {str(library.relative_to(ROOT)): library_digest}
    (output / "manifest.json").write_text(json.dumps(result, indent=2) + "\n")
    print(json.dumps(result))


if __name__ == "__main__":
    main()
