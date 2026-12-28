#!/usr/bin/env python3
"""Exercise genuine upstream tmux server and panes, entirely inside private Minik."""
import argparse
from pathlib import Path
import re
import runpy
import tempfile

from smoke import Minik, ROOT, contains, free_pages

IMAGE = ROOT / "build/tmux/minik-tmux.iso"
ELF = ROOT / "build/tmux/native/tmux/tmux"
TERMINFO = ROOT / "build/tmux/terminfo-native"
formats = runpy.run_path(str(ROOT / "tools/upgrade-image.py"))
provision = runpy.run_path(str(ROOT / "tools/disk-image.py"))["provision"]

class TmuxGuest(Minik):
    def __init__(self, *args, **kwargs):
        super().__init__(*args, **kwargs)
        self.sequence = 0

    def command(self, text, timeout=30):
        self.sequence += 1
        marker = f"TMUX_NATIVE_DONE_{self.sequence}"
        self.process.stdin.write(text.encode() + b"\r" + f"echo {marker}\r".encode())
        self.process.stdin.flush()
        output = self.until("\n" + marker, timeout=timeout)
        output += self.until("minik> ", timeout=timeout)
        if "MINIK PANIC" in output or "user panic:" in output:
            raise AssertionError(output)
        payload = output.split("\n", 1)[1]
        end = payload.rfind(f"minik> echo {marker}\n")
        if end < 0:
            raise AssertionError(f"missing native completion-command echo:\n{output}")
        return payload[:end] + "minik> "


def run(cpus, terminfo_only=False, probe_tty=False, attach_probe=False, iso=IMAGE):
    server_command = "/data/tmux -D -S /data/tmux.sock"
    if attach_probe:
        server_command += " 2> /data/tmux-errors"
    with tempfile.TemporaryDirectory(prefix=f"tmux-session-{cpus}-",
                                     dir=ROOT / "build/tmux") as directory:
        root = Path(directory)
        source = root / "source-v4.img"
        provision(source, version=4)
        guest = Minik(network=False, cpus=cpus, iso=iso, disk=source)
        try:
            contains(guest.until("minik> ", timeout=90), "/data mounted (v4")
            guest.halt()
        finally:
            guest.close()
        disk = root / "tmux-v4.img"
        entries = sorted(path for path in TERMINFO.rglob("*") if path.is_file())
        assert len(entries) == 6, entries
        additions = [f"/data/tmux={ELF}"]
        additions += [f"/data/terminfo/{path.relative_to(TERMINFO)}={path}"
                      for path in entries]
        if probe_tty:
            additions.append(f"/data/tmux-tty-probe={ROOT / 'build/tmux/tty-probe'}")
        if attach_probe:
            additions.append(f"/data/tmux-attach-probe={ROOT / 'build/tmux/attach-probe'}")
        if terminfo_only:
            bad = root / "broken.terminfo"
            bad.write_bytes(bytes(12))
            additions.append(f"/data/terminfo/b/broken={bad}")
        formats["upgrade"](source, disk, version=4, additions=additions)
        guest = TmuxGuest(network=False, cpus=cpus, iso=iso, disk=disk)
        try:
            contains(guest.until("minik> ", timeout=90), "/data mounted (v4")
            baseline = free_pages(guest.command("mem"))
            guest.command("export TERMINFO=/data/terminfo")
            guest.command("export TERM=xterm")
            contains(guest.command(server_command + " &"), "[")
            for _ in range(12):
                guest.command("ps")
                output = guest.command("/data/tmux -S /data/tmux.sock list-sessions",
                                       timeout=60)
                if "error connecting" not in output:
                    assert output == "minik> ", output
                    break
                contains(output, "No such file or directory")
            else:
                raise AssertionError("native server never established its listener")
            if terminfo_only:
                for name in ("missing-native-term", "broken"):
                    guest.command(f"export TERM={name}")
                    output = guest.command("/data/tmux -S /data/tmux.sock list-sessions")
                    contains(output, f"missing or unsuitable terminal: {name}")
                    contains(output, "sh: exit status 1")
                guest.command("export TERM=xterm")
                assert guest.command("/data/tmux -S /data/tmux.sock list-sessions") == "minik> "
            else:
                output = guest.command("/data/tmux -S /data/tmux.sock new-session -d -s demo",
                                       timeout=60)
                assert output == "minik> ", output
                output = guest.command("/data/tmux -S /data/tmux.sock list-sessions")
                contains(output, "demo:")
                assert "sh: exit status" not in output, output
                output = guest.command(
                    "/data/tmux -S /data/tmux.sock list-sessions -F '#{t:session_created}'")
                assert re.fullmatch(
                    r"(Sun|Mon|Tue|Wed|Thu|Fri|Sat) "
                    r"(Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec) "
                    r"( [1-9]|[12][0-9]|3[01]) [0-2][0-9]:[0-5][0-9]:[0-5][0-9] "
                    r"[0-9]{4}\nminik> ", output), output
                output = guest.command("/data/tmux -S /data/tmux.sock split-window -h -t demo",
                                       timeout=60)
                assert output == "minik> ", output
                output = guest.command("/data/tmux -S /data/tmux.sock list-panes -t demo")
                assert len(re.findall(r"^\d+:", output, re.M)) == 2, output
                assert "sh: exit status" not in output, output
                if probe_tty:
                    guest.command(
                        "/data/tmux -S /data/tmux.sock send-keys -t demo:0.0 /data/tmux-tty-probe C-m")
                    for _ in range(12):
                        output = guest.command(
                            "/data/tmux -S /data/tmux.sock capture-pane -p -t demo:0.0")
                        assert "sh: exit status" not in output, output
                        observed = re.search(r"NATIVE_TTY flags=\d+ min=\d+ time=\d+", output)
                        if observed:
                            print("OBSERVED " + observed.group(0), flush=True)
                            break
                    else:
                        raise AssertionError("native slave mode probe never produced its record")
                output = guest.command(
                    "/data/tmux -S /data/tmux.sock send-keys -t demo:0.0 'echo genuine-pane-one' C-m")
                assert output == "minik> ", output
                for _ in range(12):
                    output = guest.command(
                        "/data/tmux -S /data/tmux.sock capture-pane -p -t demo:0.0")
                    assert "sh: exit status" not in output, output
                    if "\ngenuine-pane-one\n" in output:
                        break
                else:
                    raise AssertionError("pane shell never produced the command's actual output")
                if attach_probe:
                    assert guest.command(
                        "/data/tmux -S /data/tmux.sock send-keys -t demo:0.1 "
                        "'echo genuine-pane-two' C-m") == "minik> "
                    for _ in range(12):
                        output = guest.command(
                            "/data/tmux -S /data/tmux.sock capture-pane -p -t demo:0.1")
                        assert "sh: exit status" not in output, output
                        if "\ngenuine-pane-two\n" in output:
                            break
                    else:
                        raise AssertionError("second pane did not execute its actual command")
                    output = guest.command("/data/tmux-attach-probe", timeout=90)
                    if "NATIVE_ATTACH" not in output:
                        output += guest.command("cat /data/tmux-errors")
                        output += guest.command("/data/tmux -S /data/tmux.sock list-sessions")
                        output += guest.command("/data/tmux -S /data/tmux.sock show-options -g prefix")
                        output += guest.command("/data/tmux -S /data/tmux.sock list-keys -T prefix d")
                    contains(output, "NATIVE_ATTACH both-pane-output/key-detach/client-status-0\n")
                    assert "sh: exit status" not in output, output
                    output = guest.command("/data/tmux -S /data/tmux.sock list-sessions")
                    contains(output, "demo:")
                    assert "sh: exit status" not in output, output
                contains(guest.command("ps"), "sh")
            output = guest.command("/data/tmux -S /data/tmux.sock kill-server", timeout=60)
            notification = r"\n?\[1\] done 0 " + re.escape(server_command) + r"\nminik> "
            # Server retirement may interrupt and redraw our completion input.
            interrupted = re.fullmatch(r"(minik> [^\n]*)\n(" + notification + ")", output)
            if interrupted and f"minik> echo TMUX_NATIVE_DONE_{guest.sequence}".startswith(
                    interrupted.group(1)):
                output = interrupted.group(2)
            assert output == "minik> " or re.fullmatch(notification, output), output
            marker = "tmux-session-shell-ok"
            output = guest.command(f"echo {marker}")
            if f"\n{marker}\n" not in "\n" + output:
                output += guest.until(f"\n{marker}", timeout=30)
                output += guest.until("minik> ", timeout=30)
            contains("\n" + output, f"\n{marker}\n")
            assert free_pages(guest.command("mem")) == baseline, "tmux session frames leaked"
            guest.halt()
        except Exception:
            print(guest.transcript.decode(errors="replace")[-18000:])
            raise
        finally:
            label = "terminfo" if terminfo_only else "panes"
            if attach_probe:
                label = "attach"
            (ROOT / f"build/tmux/session-{label}-{cpus}.log").write_bytes(guest.transcript)
            guest.close()
    checks = "terminfo/missing/malformed/server/kill" if terminfo_only else "session/split/capture/kill"
    if attach_probe:
        checks = "session/split/capture/attach/key-detach/server-survival/kill"
    print(f"PASS native tmux {checks}: {cpus} CPUs, 128 MiB")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", type=Path, default=IMAGE)
    parser.add_argument("--cpus", type=int, choices=(2, 4), default=2)
    parser.add_argument("--terminfo-only", action="store_true")
    parser.add_argument("--probe-tty", action="store_true")
    parser.add_argument("--attach-probe", action="store_true")
    args = parser.parse_args()
    if args.terminfo_only and args.attach_probe:
        parser.error("--attach-probe requires the full session scenario")
    run(args.cpus, args.terminfo_only, args.probe_tty, args.attach_probe, args.iso)
