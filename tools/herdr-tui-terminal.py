#!/usr/bin/env python3
"""Verify the original TUI CLI through the genuine native terminal-to-PTY launcher."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import runpy
import shutil
import time

from smoke import Minik, ROOT, contains, free_pages


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def run_original_ui(guest, cpus, cycle):
    session = f"minik-{cpus}-{cycle}"
    replies = []
    for attachment in range(2):
        command = f"source /data/open-{cpus}-{cycle}-{attachment}"
        guest.process.stdin.write(command.encode() + b"\r")
        guest.process.stdin.flush()
        setup = guest.until("\x1b[?1049h", timeout=120)
        if "herdr:" in setup or "tui-terminal:" in setup:
            raise AssertionError(setup)
        token = f"C{cpus}N{cycle}A{attachment}"
        guest.process.stdin.write(f"source /data/live-{cpus}-{cycle}-{attachment}\r".encode())
        guest.process.stdin.flush()
        live = guest.until(f"MINIK_TUI_LIVE_{token}", timeout=120)
        if attachment:
            contains(setup + live, f"MINIK_TUI_LIVE_C{cpus}N{cycle}A0")
        guest.process.stdin.write(b"\x02q")
        guest.process.stdin.flush()
        detached = guest.until(
            f"MINIK_TUI_OUTER_EXIT_C{cpus}N{cycle}A{attachment}", timeout=120
        )
        detached += guest.until("minik> ", timeout=30)
        if "tui-terminal:" in detached or "sh: exit status" in detached:
            raise AssertionError(detached)
        processes = guest.command("ps")
        daemon = re.findall(r"(?m)^(\d+) 1 \S+ herdr-tui\b", processes)
        if len(daemon) != 1:
            raise AssertionError(f"expected one live original daemon:\n{processes}")
        if replies and daemon[0] != replies[0]["daemon_pid"]:
            raise AssertionError("reconnection replaced the original daemon")
        replies.append(
            {"attachment": attachment, "daemon_pid": daemon[0],
             "setup_and_live": setup + live, "detached": detached, "ps": processes}
        )
    stopped = guest.command(
        f"/data/tui-terminal /data/herdr-tui session stop {session}",
        timeout=120,
    )
    contains(stopped, f"stopped session {session}")
    if "tui-terminal:" in stopped or "sh: exit status" in stopped:
        raise AssertionError(stopped)
    deadline = time.monotonic() + 120
    while True:
        processes = guest.command("ps")
        if not re.search(rf"(?m)^{replies[0]['daemon_pid']} \d+ ", processes):
            break
        if time.monotonic() >= deadline:
            log = guest.command(
                f"cat /tmp/tui-private/herdr/sessions/{session}/herdr-server.log"
            )
            raise AssertionError(f"original daemon did not exit after stop:\n{processes}\n{log}")
        time.sleep(0.05)
    return {"session": session, "attachments": replies, "stopped": stopped,
            "processes_after_cleanup": processes}


def original_ui(guest, cpus, cycle):
    try:
        return run_original_ui(guest, cpus, cycle)
    except AssertionError as error:
        if guest.process.poll() is None and b"minik> " in guest.pending:
            guest.until("minik> ", timeout=5)
            diagnostics = guest.command("ps") + guest.command("mem")
            diagnostics += guest.command(
                f"cat /tmp/tui-private/herdr/sessions/minik-{cpus}-{cycle}/herdr-server.log"
            )
            raise AssertionError(f"{error}\nOriginal guest diagnostics:\n{diagnostics}") from error
        raise


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", type=Path, required=True)
    parser.add_argument("--tui", type=Path, required=True)
    parser.add_argument("--launcher", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--stage-manifest", type=Path,
                        help="Original source producer manifest for the supplied TUI/launcher")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--full", action="store_true",
                      help="Also exercise original UI, live shell, persistent detach/reconnect and stop")
    mode.add_argument("--legacy-denial", action="store_true",
                      help="Verify denial and launcher cleanup on the unchanged legacy kernel")
    args = parser.parse_args()
    if not args.legacy_denial and args.stage_manifest is None:
        parser.error("positive execution requires --stage-manifest from the actual source producer")
    iso, tui, launcher, output = (
        path.resolve() for path in (args.iso, args.tui, args.launcher, args.out)
    )
    for path in (iso, tui, launcher, output):
        if not path.is_relative_to(ROOT / "build"):
            raise ValueError("use only isolated build artifacts")
    for path in (tui, launcher):
        data = path.read_bytes()
        if data[:7] != b"\x7fELF\x02\x01\x01" or data[18:20] != b"\x3e\x00":
            raise ValueError(f"expected actual native x86_64 ELF: {path}")
    source = ROOT / "build/herdr-core-large-source-v4.img"
    inputs = {str(path.relative_to(ROOT)): digest(path) for path in (source, iso, tui, launcher)}
    inputs["tools/herdr-tui-terminal.py"] = digest(Path(__file__))
    producer = None
    if args.stage_manifest:
        manifest = args.stage_manifest.resolve()
        if not manifest.is_relative_to(ROOT / "build"):
            raise ValueError("use an isolated source producer manifest")
        producer = json.loads(manifest.read_text())
        if producer["tui"] != "fc0f99a5c54e40e60270c4f91c20ebaef03bb924":
            raise ValueError("expected the pinned original TUI source producer")
        inputs[str(manifest.relative_to(ROOT))] = digest(manifest)
        for path, expected in {
            **producer["source_inputs_sha256"], **producer.get("link_inputs_sha256", {}),
        }.items():
            candidate = (ROOT / path).resolve()
            if not candidate.is_relative_to(ROOT) or digest(candidate) != expected:
                raise ValueError(f"source producer input changed: {path}")
            inputs[path] = expected
    output.mkdir(exist_ok=False)
    seed = output / "seed.img"
    payloads = [f"/data/herdr-tui={tui}", f"/data/tui-terminal={launcher}"]
    if args.full:
        for cpus in (2, 4):
            for cycle in range(2):
                for attachment in range(2):
                    name = f"live-{cpus}-{cycle}-{attachment}"
                    script = output / name
                    # The expected token is absent from typed input, so input echo cannot pass.
                    script.write_text(
                        f"set PROOF=MINIK_TUI_LIVE_C{cpus}N{cycle}A{attachment}\n"
                        "/bin/echo ${PROOF}\n"
                    )
                    payloads.append(f"/data/{name}={script}")
                    outer_name = f"open-{cpus}-{cycle}-{attachment}"
                    outer_script = output / outer_name
                    outer_script.write_text(
                        f"/data/tui-terminal /data/herdr-tui --session minik-{cpus}-{cycle}\n"
                        f"/bin/echo MINIK_TUI_OUTER_EXIT_C{cpus}N{cycle}A{attachment}\n"
                    )
                    payloads.append(f"/data/{outer_name}={outer_script}")
    runpy.run_path(str(ROOT / "tools/upgrade-image.py"))["upgrade"](
        source,
        seed,
        5,
        payloads,
    )
    results = []
    for cpus in (2, 4):
        disk = output / f"private-{cpus}.img"
        shutil.copyfile(seed, disk)
        guest = Minik(iso=iso, disk=disk, cpus=cpus, network=False)
        failure = None
        try:
            contains(guest.until("minik> ", timeout=120), "/data mounted (v5")
            if args.full:
                guest.command("write /tmp/herdr-config onboarding=false")
                guest.command("export HERDR_CONFIG_PATH=/tmp/herdr-config")
                guest.command("export SHELL=/bin/sh")
                guest.command("export XDG_CONFIG_HOME=/tmp/tui-private")
            baseline = free_pages(guest.command("mem"))
            cycles = []
            for cycle in range(2):
                reply = guest.command(
                    ("control profile light " if args.legacy_denial else "")
                    + "/data/tui-terminal /data/herdr-tui --version",
                    timeout=120,
                )
                if args.legacy_denial:
                    contains(reply, "tui-terminal:")
                    contains(reply, "error -1")
                    contains(reply, "profile: wait kind=0 status=1 detail=0")
                    if "herdr 0.9.5" in reply:
                        raise AssertionError("legacy kernel unexpectedly executed private original CLI")
                else:
                    contains(reply, "herdr 0.9.5")
                    if "tui-terminal:" in reply or "sh: exit status" in reply:
                        raise AssertionError(reply)
                full = original_ui(guest, cpus, cycle) if args.full else None
                after = free_pages(guest.command("mem"))
                if after != baseline:
                    raise AssertionError(f"native launcher/CLI leaked pages: {baseline} -> {after}")
                cycles.append({"reply": reply, "full_original_ui": full,
                               "free_pages_before_after": baseline})
            guest.halt()
            stacks = [
                dict(zip(("cpu", "used", "budget", "margin"), map(int, match)))
                for match in re.findall(
                    rb"CPU (\d+) dispatch stack used=(\d+) budget=(\d+) margin=(\d+)",
                    guest.transcript,
                )
            ]
            if ({stack["cpu"] for stack in stacks} != set(range(cpus))
                    or len(stacks) != cpus
                    or any(stack["budget"] != 65536 or stack["margin"] < 8192
                           or stack["used"] + stack["margin"] != 65536
                           for stack in stacks)):
                raise AssertionError(f"all-CPU dispatch stack guard failed: {stacks}")
            results.append({
                "cpus": cpus, "guest_mib": 128, "cycles": cycles, "halt": True,
                "dispatch_stacks": stacks, "stopped_disk_sha256": digest(disk),
                "serial_sha256": hashlib.sha256(guest.transcript).hexdigest(),
            })
        except AssertionError as error:
            failure = {
                "result": "FAIL",
                "full_original_ui_requested": args.full,
                "cpus": cpus,
                "guest_mib": 128,
                "error": str(error),
                "inputs_sha256": inputs,
                "source_producer": producer,
                "physical_console_handoff": (
                    "legacy profile wrapper" if args.legacy_denial else
                    "direct foreground child selected by the real Console controller; no ancestor inheritance"
                ),
                "seed_sha256": digest(seed),
                "serial_sha256": hashlib.sha256(guest.transcript).hexdigest(),
                "halt": False,
            }
            raise
        finally:
            (output / f"serial-{cpus}.log").write_bytes(guest.transcript)
            guest.close()
            if failure is not None:
                failure["stopped_disk_sha256"] = digest(disk)
                (output / "failure.json").write_text(json.dumps(failure, indent=2) + "\n")
    for path, expected in inputs.items():
        if digest(ROOT / path) != expected:
            raise AssertionError(f"input artifact changed: {path}")
    result = {
        "result": "PASS",
        "scope": ("private spawn denied on frozen legacy kernel; real native launcher cleanup, not TUI execution"
                  if args.legacy_denial else
                  "original UI and live shell through real PTY, persistent daemon across reconnect, stop/reclaim"
                  if args.full else
                  "original CLI via real native PTY and explicit private spawn, not full TUI execution"),
        "inputs_sha256": inputs,
        "seed_sha256": digest(seed),
        "source_producer": producer,
        "results": results,
        "source_inputs_sha256": {
            path: digest(ROOT / path)
            for path in (
                "tools/herdr-tui-terminal.py",
                "tools/prepare-herdr-tui.py",
                "ports/rust-std/prepare.py",
                "ports/herdr-native/tui_terminal.rs",
                "ports/herdr-native/tui_platform.rs",
                "ports/herdr-native/tui_process.rs",
            )
        },
    }
    (output / "manifest.json").write_text(json.dumps(result, indent=2) + "\n")
    print(json.dumps(result))


if __name__ == "__main__":
    main()
