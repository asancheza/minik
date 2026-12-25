#!/usr/bin/env python3
"""Measure boot-to-shell and serial echo latency on private, offline QEMU guests."""
import argparse
from datetime import datetime, timezone
import gzip
import hashlib
import html
import json
import math
from pathlib import Path
import re
import select
import statistics
import subprocess
import time

ROOT = Path(__file__).resolve().parent.parent
BUILD = ROOT / "build/os-comparison"
SYSTEMS = {
    "minik": {"version": "0.1", "image": "minik.iso",
              "source": "https://github.com/asancheza/minik", "format": "ISO"},
    "alpine": {"version": "3.25.1 virtual x86_64", "image": "alpine.iso",
               "source": "https://dl-cdn.alpinelinux.org/alpine/v3.25/releases/x86_64/alpine-virt-3.25.1-x86_64.iso",
               "format": "ISO",
               "sha256": "898a1dbca84095f8d154feb34c190d2e7d0c158057bf4013b41b666212d57352"},
    "core": {"version": "CorePure64 17.1", "image": "core.iso",
             "source": "http://tinycorelinux.net/17.x/x86_64/release/CorePure64-17.1.iso",
             "format": "ISO"},
    "kolibri": {"version": "0.7.7.0-9286-g3bab28f5", "image": "kolibri.img",
                "source": "https://builds.kolibrios.org/ci/0.7.7.0-9286-g3bab28f5/en_US/kolibrios-0.7.7.0-9286-g3bab28f5-en_US.img",
                "format": "floppy",
                "sha256": "739df3f2ece9d09ad2a57feed3e8788115ee6c4810a568af627e8f30883c012b"},
}


def summary(values):
    ordered = sorted(values)
    return {"median": statistics.median(ordered),
            "p95": ordered[math.ceil(len(ordered) * .95) - 1],
            "min": ordered[0], "max": ordered[-1]}


def newc(name, data, inode):
    encoded = name.encode() + b"\0"
    fields = [inode, 0o100644, 0, 0, 1, 0, len(data), 0, 0, 0, 0, len(encoded), 0]
    entry = b"070701" + "".join(f"{value:08x}" for value in fields).encode() + encoded
    entry += b"\0" * (-len(entry) % 4)
    entry += data + b"\0" * (-len(data) % 4)
    return entry


def archive_file(archive, wanted):
    offset = 0
    while offset + 110 <= len(archive):
        header = archive[offset:offset + 110]
        if header[:6] != b"070701":
            raise ValueError("Expected a newc initramfs")
        length, size = int(header[94:102], 16), int(header[54:62], 16)
        name = archive[offset + 110:offset + 110 + length - 1].decode()
        offset = (offset + 110 + length + 3) & ~3
        data = archive[offset:offset + size]
        offset = (offset + size + 3) & ~3
        if name == wanted:
            return data
        if name == "TRAILER!!!":
            break
    raise ValueError(f"Missing initramfs file: {wanted}")


def prepare_linux(name):
    tree = BUILD / f"{name}-iso"
    if tree.exists():
        raise ValueError(f"Private ISO directory already exists: {tree}")
    subprocess.run(["xorriso", "-osirrox", "on", "-indev", str(BUILD / f"{name}.iso"),
                    "-extract", "/", str(tree)], check=True)
    # Extracted ISO files are read-only; only private benchmark copies are changed.
    config = tree / ("boot/syslinux/syslinux.cfg" if name == "alpine"
                     else "boot/isolinux/isolinux.cfg")
    config.chmod(0o644)
    text = config.read_text()
    text = re.sub(r"(?im)^timeout\s+\d+", "TIMEOUT 1", text)
    text = re.sub(r"(?im)^prompt\s+\d+", "PROMPT 0", text)
    text = re.sub(r"(?im)^(\s*append .*)$", r"\1 console=ttyS0,115200", text)
    if name == "core":
        image = tree / "boot/corepure64.gz"
        image.chmod(0o644)
        original = image.read_bytes()
        inittab = archive_file(gzip.decompress(original), "etc/inittab")
        inittab = inittab.replace(
            b"tty1::respawn:/sbin/getty -nl /sbin/autologin 38400 tty1",
            b"ttyS0::respawn:/sbin/getty -nl /sbin/autologin 115200 ttyS0")
        overlay = newc("etc/inittab", inittab, 1) + newc("TRAILER!!!", b"", 2)
        image.write_bytes(original + gzip.compress(overlay, mtime=0))
        text = re.sub(r"(?im)^(\s*append .*)$", r"\1 base norestore", text)
    config.write_text(text)
    bootloader = "boot/syslinux/isolinux.bin" if name == "alpine" else "boot/isolinux/isolinux.bin"
    subprocess.run(["xorriso", "-as", "mkisofs", "-quiet", "-iso-level", "3", "-R", "-J", "-b", bootloader,
                    "-c", "boot/benchmark.cat", "-no-emul-boot", "-boot-load-size", "4",
                    "-boot-info-table", "-o", str(BUILD / f"{name}-serial.iso"), str(tree)],
                   check=True)


def wait_output(process, transcript, pattern, timeout):
    deadline = time.monotonic() + timeout
    start = len(transcript)
    while time.monotonic() < deadline:
        text = transcript[start:].decode(errors="replace").replace("\r", "")
        fatal = re.search(r"^(?:.*Kernel panic - not syncing.*|MINIK PANIC.*)$", text, re.M)
        if fatal:
            raise RuntimeError(fatal[0])
        if re.search(pattern, text, re.M):
            return text
        if select.select([process.stdout], [], [], .01)[0]:
            chunk = process.stdout.read(8192)
            if not chunk:
                raise RuntimeError(f"QEMU exited: {process.poll()}")
            transcript.extend(chunk)
    raise TimeoutError(f"Serial timeout: {pattern}")


def command(process, transcript, text, token):
    process.stdin.write(text.encode() + b"\r")
    process.stdin.flush()
    return wait_output(process, transcript, rf"^{re.escape(token)}$", 20)


def run_guest(name, ram, sample):
    iso = BUILD / (SYSTEMS["minik"]["image"] if name == "minik" else f"{name}-serial.iso")
    args = ["qemu-system-x86_64", "-machine", "pc", "-accel", "tcg,thread=single",
            "-cpu", "qemu64,+nx,+rdrand", "-m", str(ram), "-smp", "1",
            "-display", "none", "-serial", "stdio", "-monitor", "none",
            "-nic", "none", "-no-reboot", "-cdrom", str(iso)]
    transcript = bytearray()
    started = time.monotonic()
    process = subprocess.Popen(args, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                               stderr=subprocess.STDOUT, bufsize=0)
    result = {"ram_mib": ram, "sample": sample, "qemu_args": args}
    try:
        if name == "minik":
            wait_output(process, transcript, r"minik> ", 90)
        elif name == "alpine":
            wait_output(process, transcript, r"login: ", 90)
            process.stdin.write(b"root\r")
            process.stdin.flush()
            wait_output(process, transcript, r"(?:localhost|alpine):.*# ", 30)
        else:
            wait_output(process, transcript, r"tc@.*[$] ", 90)
        command(process, transcript, "echo BENCH_READY", "BENCH_READY")
        result["boot_to_verified_shell_ms"] = (time.monotonic() - started) * 1000
        time.sleep(1)
        latencies = []
        for index in range(7):
            token = f"BENCH_ECHO_{index}"
            begin = time.monotonic()
            command(process, transcript, f"echo {token}", token)
            latencies.append((time.monotonic() - begin) * 1000)
        result["echo_roundtrip_ms"] = latencies
        time.sleep(1)
        external = []
        for index in range(7):
            token = f"BENCH_EXTERNAL_{index}"
            begin = time.monotonic()
            command(process, transcript, f"/bin/echo {token}", token)
            external.append((time.monotonic() - begin) * 1000)
        result["external_echo_roundtrip_ms"] = external
        if name == "minik":
            result["echo_implementation"] = "External /bin/echo (native ELF)"
        else:
            text = command(process, transcript, "type echo; echo BENCH_ECHO_KIND", "BENCH_ECHO_KIND")
            match = re.search(r"^echo is .+$", text, re.M)
            if not match:
                raise ValueError("Missing shell echo implementation diagnostic")
            result["echo_implementation"] = match[0]
        status = Path(f"/proc/{process.pid}/status").read_text()
        result["qemu_host_rss_kib"] = int(re.search(r"VmRSS:\s+(\d+) kB", status)[1])
        if name == "minik":
            process.stdin.write(b"mem\r")
            process.stdin.flush()
            text = wait_output(process, transcript, r"allocation: zeroed page", 20)
            match = re.search(r"pages: total=(\d+) free=(\d+)", text)
            if not match:
                raise ValueError("Missing Minik page counters")
            result["memory"] = {"managed_total_kib": int(match[1]) * 4,
                                "managed_free_kib": int(match[2]) * 4}
        else:
            text = command(process, transcript, "cat /proc/meminfo; echo BENCH_MEMORY", "BENCH_MEMORY")
            result["memory"] = {key: int(value) for key, value in
                                re.findall(r"^(MemTotal|MemFree|MemAvailable):\s+(\d+) kB", text, re.M)}
            if "MemTotal" not in result["memory"]:
                raise ValueError("Missing Linux memory counters")
        result["status"] = "ok"
    except (TimeoutError, RuntimeError, ValueError) as error:
        result.update(status="failed", error=str(error))
    finally:
        if process.poll() is None:
            process.terminate()
            try:
                process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait(timeout=5)
        process.stdin.close()
        process.stdout.close()
        log = BUILD / f"{name}-{ram}-{sample}.log"
        log.write_bytes(transcript)
        result["log"] = str(log.relative_to(ROOT))
    return result


def verified_image(name, spec):
    image = BUILD / spec["image"]
    data = image.read_bytes()
    digest = hashlib.sha256(data).hexdigest()
    if "sha256" in spec and digest != spec["sha256"]:
        raise ValueError(f"{name}: upstream SHA-256 mismatch")
    if name == "core":
        expected = (BUILD / "core.md5").read_text().split()[0]
        if hashlib.md5(data).hexdigest() != expected:
            raise ValueError("CorePure64: upstream MD5 mismatch")
    return data, digest


def image_metadata(name, spec):
    data, digest = verified_image(name, spec)
    return {**spec, "bytes": len(data), "sha256": digest,
            "measurement": "downloaded image" if name != "minik" else "locally built image",
            "benchmark_image_sha256": hashlib.sha256(
                (BUILD / f"{name}-serial.iso").read_bytes()).hexdigest()
            if name in ("alpine", "core") else digest}


def render_home(report):
    if set(report["results"]) != {"minik", "alpine", "core"}:
        raise ValueError("Home requires all three serial-shell systems")
    for result in report["results"].values():
        if "boot_ms" not in result or any(sample["status"] != "ok" for sample in result["samples"]):
            raise ValueError("Do not publish incomplete boot comparisons")
    counts = {len(result["samples"]) for result in report["results"].values()}
    if len(counts) != 1:
        raise ValueError("Home requires equal boot sample counts")
    count = counts.pop()
    ram = report["guest_ram_mib"]
    qemu = html.escape(report["qemu_version"])
    architecture = html.escape(report["host_architecture"])
    quota, period = report["docker_cpu_limit"].split()
    cpu_limit = "uncapped" if quota == "max" else f"capped at {int(quota) / int(period):g} host CPU(s)"
    native = report["native"]
    workloads = {result["workload"]: result for result in native["results"]}
    image = report["images"]["minik"]["bytes"] / 1048576
    boot = report["results"]["minik"]["boot_ms"]["median"] / 1000
    rows, memory_rows = [], []
    for name, label in (("minik", "Minik 0.1"), ("core", "CorePure64 17.1"),
                        ("alpine", "Alpine 3.25.1 virtual")):
        result, artifact = report["results"][name], report["images"][name]
        rows.append(
            f'<tr><th scope="row">{label}</th><td>{artifact["bytes"] / 1048576:.2f} MiB</td>'
            f'<td>{result["boot_ms"]["median"] / 1000:.2f} s</td>'
            f'<td>{result["boot_ms"]["p95"] / 1000:.2f} s</td>'
            f'<td>{result["echo_ms"]["median"]:.2f} ms</td>'
            f'<td>{result["external_echo_ms"]["median"]:.2f} ms</td></tr>')
        samples = [sample["memory"] for sample in result["samples"]]
        key = "managed_free_kib" if name == "minik" else "MemAvailable"
        memory = statistics.median(sample[key] for sample in samples) / 1024
        diagnostic = "Free managed pages" if name == "minik" else "Linux MemAvailable"
        total_key = "managed_total_kib" if name == "minik" else "MemTotal"
        total = statistics.median(sample[total_key] for sample in samples) / 1024
        rss = result["qemu_rss_kib"]["median"] / 1024
        successful_ram = [report["guest_ram_mib"]] + [
            sample["ram_mib"] for sample in result["ram_probes"] if sample["status"] == "ok"]
        lowest = min(successful_ram)
        memory_rows.append(f'<tr><th scope="row">{label}</th><td>{total:.2f} MiB</td><td>{diagnostic}</td>'
                           f'<td>{memory:.2f} MiB</td><td>{rss:.2f} MiB</td><td>{lowest} MiB</td></tr>')
    kolibri = report["images"]["kolibri"]
    rows.append(f'<tr><th scope="row">KolibriOS (32-bit floppy)</th>'
                f'<td>{kolibri["bytes"] / 1048576:.2f} MiB</td>'
                '<td colspan="4">Size only; graphical guest not timed</td></tr>')
    cpu, hot, scan = (workloads[name]["summary"] for name in ("bench-cpu", "bench-hot", "bench-scan"))
    date = html.escape(report["measured_at"][:10])
    minik_samples = report["results"]["minik"]["samples"]
    free = statistics.median(sample["memory"]["managed_free_kib"] for sample in minik_samples) / 1024
    allocated = statistics.median(
        sample["memory"]["managed_total_kib"] - sample["memory"]["managed_free_kib"]
        for sample in minik_samples) / 1024
    echo = report["results"]["minik"]["echo_ms"]["median"]
    before_after = ""
    compiler_table = ""
    if "compiler_experiment" in report:
        experiment = report["compiler_experiment"]
        candidate = experiment["candidate"]["results"]["minik"]
        candidate_workloads = {item["workload"]: item["summary"]
                               for item in experiment["native"]["results"]}
        candidate_cpu, candidate_hot, candidate_scan = (
            candidate_workloads[key] for key in ("bench-cpu", "bench-hot", "bench-scan"))
        compiler_table = f'''
      <div class="benchmark-table" role="region" aria-label="Rust compiler optimization experiment" tabindex="0"><table><caption>Compiler experiment: O2 retained; O3 is not faster on every workload</caption><thead><tr><th scope="col">Release profile</th><th scope="col">CPU median</th><th scope="col">Hot read median</th><th scope="col">Stream median</th><th scope="col">Shell echo median</th></tr></thead><tbody>
        <tr><th scope="row">O2 / current</th><td>{cpu["median_batch_ms"]} ms</td><td>{hot["median_batch_ms"]} ms</td><td>{scan["median_batch_ms"]} ms</td><td>{echo:.2f} ms</td></tr>
        <tr><th scope="row">O3 / candidate</th><td>{candidate_cpu["median_batch_ms"]} ms</td><td>{candidate_hot["median_batch_ms"]} ms</td><td>{candidate_scan["median_batch_ms"]} ms</td><td>{candidate["echo_ms"]["median"]:.2f} ms</td></tr>
      </tbody></table></div>
      <p class="section-note">Both use one codegen unit, panic=abort, generic x86_64 and no LTO. Each workload has seven verified batches; shell echo has seven boots. O3 was tested in a private ISO, not enabled globally. Runs are sequential on a shared host, not isolated compiler microbenchmarks. Thin LTO could not build because of conflicting LLVM Code Model flags with Rust's precompiled core; no model-of-code safety settings were changed to force it.</p>'''
    if "before" in report:
        before = report["before"]
        if any(before[key] != report[key] for key in (
                "guest_ram_mib", "vcpus", "acceleration", "qemu_version", "docker_cpu_limit")):
            raise ValueError("Before/after guest and emulator configuration must match")
        old, new = before["results"]["minik"], report["results"]["minik"]
        improvement = (1 - new["echo_ms"]["median"] / old["echo_ms"]["median"]) * 100
        before_after = f'''
      <div class="benchmark-table" role="region" aria-label="Minik before and after blocking child waits" tabindex="0"><table><caption>Minik before / after: blocking child completion instead of 10 ms polling</caption><thead><tr><th scope="col">Version measured</th><th scope="col">Boot median</th><th scope="col">Echo median</th><th scope="col">Echo p95</th></tr></thead><tbody>
        <tr><th scope="row">Before</th><td>{old["boot_ms"]["median"] / 1000:.2f} s</td><td>{old["echo_ms"]["median"]:.2f} ms</td><td>{old["echo_ms"]["p95"]:.2f} ms</td></tr>
        <tr><th scope="row">Blocking wait</th><td>{new["boot_ms"]["median"] / 1000:.2f} s</td><td>{new["echo_ms"]["median"]:.2f} ms</td><td>{new["echo_ms"]["p95"]:.2f} ms</td></tr>
      </tbody></table></div>
      <p class="section-note">The measured serial burst median decreased by {improvement:.1f}%. Normal pipeline waits now block until the child exits, using the existing kernel WAIT syscall, instead of polling every 10 ms. Background jobs and cancellable foreground console ownership retain their existing polling behavior. Before and after are separate seven-boot runs on the same shared-host configuration, not an isolated hardware experiment. Both full reports remain in the raw evidence.</p>'''
    markup = f'''    <section id="benchmarks" class="section wrap" aria-labelledby="benchmarks-title">
      <div class="section-heading"><div><p class="eyebrow">Measured / {date}</p><h2 id="benchmarks-title">Small, measured.<br>Not assumed.</h2></div><p>Real offline guests, one CPU and {ram} MiB each. {count} boots per OS, rotating run order. These are scoped measurements on a shared emulation host, not a claim to be the world's lightest or fastest OS.</p></div>
      <div class="benchmark-stats">
        <article><strong>{image:.2f} MiB</strong><span>Current locally built ISO</span></article>
        <article><strong>{ram} MiB</strong><span>Assigned guest RAM, not consumption</span></article>
        <article><strong>{boot:.2f} s</strong><span>Median verified shell startup</span></article>
        <article><strong>{echo:.2f} ms</strong><span>Median serial command burst round trip</span></article>
        <article><strong>{free:.2f} MiB</strong><span>Free managed RAM, not all guest RAM</span></article>
        <article><strong>{allocated:.2f} MiB</strong><span>Allocated managed pages; excludes static kernel</span></article>
      </div>
      <div class="benchmark-table" role="region" aria-label="Image size and serial-shell measurements" tabindex="0">
        <table><caption>Bootable images and console measurements</caption><thead><tr><th scope="col">System / variant</th><th scope="col">Image size</th><th scope="col">Boot median</th><th scope="col">Boot p95</th><th scope="col">Shell echo median</th><th scope="col">External echo median</th></tr></thead><tbody>
          {"".join(rows)}
        </tbody></table>
      </div>
      {before_after}
      {compiler_table}
      <p class="section-note">Image sizes are measured bytes, not installed footprint; variants ship different features. Minik excludes disk-only apps. KolibriOS's smaller floppy is not its full LiveCD. <a href="https://menuetos.net/download.htm">Menuet64 1.65.00</a> also advertises a 1.44 MB diskette image: upstream-reported only, not downloaded or benchmarked here.</p>
      <p class="section-note">Boot time runs from starting QEMU through a verified shell echo, including BIOS, bootloader, init and Linux login. Linux private copies use a 0.1-second menu timeout and serial console; Core uses serial autologin and base/norestore. Host image caches are not flushed. Shell echo uses a Linux shell builtin versus Minik's separate native process; external echo explicitly executes /bin/echo on every OS. Each sample ends on the matching output line, not the next prompt, then immediately sends the next command: this measures <strong>rapid serial burst responsiveness, not isolated CPU speed or syscall latency</strong>.</p>
      <div class="benchmark-table" role="region" aria-label="Memory diagnostics with distinct accounting" tabindex="0"><table><caption>{ram} MiB assigned in the main comparison; memory accounting is not equivalent</caption><thead><tr><th scope="col">System</th><th scope="col">Reported memory total</th><th scope="col">Guest diagnostic</th><th scope="col">Median free / available</th><th scope="col">Whole QEMU RSS</th><th scope="col">Lowest successful RAM tested</th></tr></thead><tbody>{"".join(memory_rows)}</tbody></table></div>
      <p class="section-note">Minik counts free pages in its managed allocator, excluding reserved/unmanaged RAM and static kernel storage, while the memory command runs. Linux MemAvailable estimates reclaimable memory during cat. Neither subtraction from {ram} MiB is an equivalent OS working-set measurement. QEMU RSS includes the emulator, mapped RAM and images inside Docker, not just the guest OS. RAM probes try requested capacities once; the lowest success is not a proven minimum. Peak workload memory is not measured.</p>
      <details class="benchmark-method"><summary>Memory diagnostics, native workloads and reproduction</summary>
        <p>Minik's separate, checksum-verified native run: CPU median {cpu["median_batch_ms"]} ms / p95 {cpu["p95_batch_ms"]} ms; hot reads {hot["median_batch_ms"]} ms / {hot["aggregate_bytes_per_second"] / 1048576:.2f} MiB/s; streaming reads {scan["median_batch_ms"]} ms / {scan["aggregate_bytes_per_second"] / 1048576:.2f} MiB/s. Seven batches each, one vCPU. Hot reads verify four 16 KiB passes after warming; streaming verifies four 128 KiB passes. Guest timing resolution is 1 ms. These workloads were <strong>not run on the other OSes</strong>; no cross-OS CPU or disk winner is claimed.</p>
        <p>{qemu}; qemu64 + NX/RDRAND, PC BIOS, single-thread TCG on a {architecture} Docker host; the comparison container is {cpu_limit}. No network or persistent disk in the boot comparison. Other host workloads remain active. Minimum RAM, physical-hardware results, security and feature parity are not established.</p>
        <p><a href="os-comparison.json">Raw samples, checksums and console evidence</a> · <a href="https://github.com/asancheza/minik/blob/main/tools/os-comparison.py">Comparison runner</a> · <a href="performance.md#cross-os-image-and-boot-comparison">Sources and exact reproduction</a></p>
      </details>
    </section>'''
    return "\n".join(line.rstrip() for line in markup.splitlines())


def capture_transcripts(report):
    for result in report["results"].values():
        for sample in result["samples"] + result["ram_probes"]:
            if "serial_transcript" not in sample:
                sample["serial_transcript"] = (ROOT / sample["log"]).read_text(errors="replace")


def publish_measurements(report, output, native_path=BUILD / "native.json", before_path=None,
                         compiler_path=None, compiler_native_path=None):
    capture_transcripts(report)
    native = json.loads(native_path.read_text())
    if native["isos"]["cached"]["sha256"] != report["images"]["minik"]["sha256"]:
        raise ValueError("Native workloads and boot comparison must use the same Minik ISO")
    if any(item["cpus"] != 1 for item in native["results"]):
        raise ValueError("Home native workloads require one CPU")
    report["definitions"]["burst_measurement"] = (
        "Samples end on the matching echo output line, not the next shell prompt, "
        "and immediately send the next command. Previous child completion/prompt "
        "delays can therefore affect the next sample. This is rapid serial burst "
        "responsiveness, not isolated idle-command latency.")
    native["serial_transcripts"] = {
        result["workload"]: native_path.with_name(
            f'{native_path.stem}-cached-1-{result["workload"]}.log').read_text(errors="replace")
        for result in native["results"]}
    report["native"] = native
    if before_path is not None:
        report["before"] = json.loads(before_path.read_text())
    if compiler_path is not None:
        candidate = json.loads(compiler_path.read_text())
        compiler_native = json.loads(compiler_native_path.read_text())
        if compiler_native["isos"]["cached"]["sha256"] != candidate["images"]["minik"]["sha256"]:
            raise ValueError("Compiler candidate native and boot ISO hashes must match")
        if any(candidate[key] != report[key] for key in (
                "guest_ram_mib", "vcpus", "acceleration", "qemu_version",
                "docker_cpu_limit", "host_architecture")):
            raise ValueError("Compiler candidate guest and emulator configuration must match")
        if any(item["cpus"] != 1 for item in compiler_native["results"]):
            raise ValueError("Compiler candidate native workloads require one CPU")
        if any(sample["status"] != "ok" for sample in candidate["results"]["minik"]["samples"]):
            raise ValueError("Do not publish failed compiler candidate boots")
        for sample in candidate["results"]["minik"]["samples"]:
            # Candidate logs use the same guest names; preserve captured transcripts
            # before any later measurement overwrites these diagnostic files.
            if "serial_transcript" not in sample:
                raise ValueError("Compiler candidate transcripts must be captured before rerunning guests")
        compiler_native["serial_transcripts"] = {
            item["workload"]: compiler_native_path.with_name(
                f'{compiler_native_path.stem}-cached-1-{item["workload"]}.log').read_text(errors="replace")
            for item in compiler_native["results"]}
        report["compiler_experiment"] = {
            "baseline_profile": {"opt_level": 2, "codegen_units": 1, "lto": False, "panic": "abort"},
            "candidate_profile": {"opt_level": 3, "codegen_units": 1, "lto": False, "panic": "abort"},
            "candidate": candidate, "native": compiler_native,
            "thin_lto": {"status": "build failed",
                         "reason": "LLVM Code Model flags conflict with Rust's precompiled core"},
            "decision": "Keep the existing O2 profile; no consistent overall improvement established"}
    report["references"] = {"menuet64": {
        "version": "1.65.00", "source": "https://menuetos.net/download.htm",
        "upstream_reported_image": "1.44 MB diskette",
        "status": "Not downloaded or benchmarked; download returns an HTML interstitial"}}
    block = render_home(report)
    index = ROOT / "docs/index.html"
    text = index.read_text()
    start, end = "<!-- os-comparison:start -->", "<!-- os-comparison:end -->"
    if text.count(start) != 1 or text.count(end) != 1:
        raise ValueError("Expected one home benchmark insertion point")
    text = re.sub(re.escape(start) + r".*?" + re.escape(end),
                  lambda _: start + "\n" + block + "\n    " + end, text, flags=re.S)
    output.write_text(json.dumps(report, indent=2) + "\n")
    index.write_text(text)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--prepare", action="store_true")
    parser.add_argument("--capture", action="store_true", help="Capture existing console logs; run no guests")
    parser.add_argument("--render", action="store_true",
                        help="Attach native evidence and update home from an existing report; no guests run")
    parser.add_argument("--samples", type=int, default=7)
    parser.add_argument("--iso", type=Path, default=BUILD / "minik.iso",
                        help="Minik ISO inside build/os-comparison; original images are never replaced")
    parser.add_argument("--native-report", type=Path, default=BUILD / "native.json")
    parser.add_argument("--before", type=Path, help="Preserve a prior complete report and render before/after")
    parser.add_argument("--compiler-report", type=Path)
    parser.add_argument("--compiler-native-report", type=Path)
    parser.add_argument("--systems", nargs="+", choices=("minik", "alpine", "core"),
                        default=["minik", "alpine", "core"])
    parser.add_argument("--ram", type=int, default=128)
    parser.add_argument("--probe-ram", nargs="*", type=int, default=[])
    parser.add_argument("--output", type=Path, default=ROOT / "docs/os-comparison.json")
    args = parser.parse_args()
    if bool(args.compiler_report) != bool(args.compiler_native_report):
        parser.error("Provide both compiler report paths")
    if args.capture:
        report = json.loads(args.output.read_text())
        capture_transcripts(report)
        args.output.write_text(json.dumps(report, indent=2) + "\n")
        return
    if args.render:
        publish_measurements(json.loads(args.output.read_text()), args.output,
                             args.native_report, args.before,
                             args.compiler_report, args.compiler_native_report)
        return
    if args.samples < 1 or args.ram < 1 or any(ram < 1 for ram in args.probe_ram):
        parser.error("Sample count and RAM must be positive")
    SYSTEMS["minik"]["image"] = str(args.iso.resolve().relative_to(BUILD.resolve()))
    if args.prepare:
        for name in ("alpine", "core"):
            # Validate downloaded images before modifying private copies.
            verified_image(name, SYSTEMS[name])
            prepare_linux(name)
    report = {
        "schema": 1, "measured_at": datetime.now(timezone.utc).isoformat(),
        "source_revision": subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip(),
        "source_dirty_paths": subprocess.check_output(["git", "status", "--porcelain"], cwd=ROOT, text=True).splitlines(),
        "qemu_version": subprocess.check_output(["qemu-system-x86_64", "--version"], text=True).splitlines()[0],
        "host_architecture": subprocess.check_output(["uname", "-m"], text=True).strip(),
        "docker_cpu_limit": Path("/sys/fs/cgroup/cpu.max").read_text().strip(),
        "guest_ram_mib": args.ram, "vcpus": 1, "acceleration": "TCG single-thread",
        "definitions": {
            "boot": "Host monotonic time from starting QEMU through a verified echo in the guest shell. Includes BIOS, bootloader, init and serial login. ISO files may be host-cached; not cold physical-disk boot.",
            "linux_changes": "Private ISO copies: 0.1-second bootloader timeout and ttyS0 console. CorePure64 additionally gets serial autologin in an appended initramfs, plus base/norestore. Original download sizes remain separate.",
            "echo": "Seven serial shell echo round trips per boot after one second settling; each ends on the matching output line, not the next prompt, then the next command is sent immediately. Thus preceding process reaping/prompt delays can affect the next sample: burst responsiveness, not isolated idle-command latency. Includes console transport, polling, scheduling and execution. Linux uses its shell builtin, Minik spawns a native process. Not CPU throughput or syscall latency.",
            "external_echo": "Seven separate /bin/echo round trips per boot after another second settling. Explicit external executable on every OS; different binaries/libcs remain. Not an isolated process-spawn or CPU benchmark.",
            "rss": "Linux-container VmRSS of the entire QEMU process after echoes. Includes emulator overhead, mapped guest RAM and images; NOT guest OS working set.",
            "memory": "Minik reports managed physical pages while the mem command runs (excludes reserved/unmanaged RAM). Linux reports /proc/meminfo during cat. MemFree and MemAvailable differ; not interchangeable OS-used measurements.",
            "p95": "Nearest rank. With seven boot samples, p95 is the maximum.",
            "ram_probe": "One boot per requested capacity. Lowest success is only the lowest TESTED capacity, not a proven minimum.",
            "scope": "No NIC, no persistent disk, one vCPU, same QEMU machine/CPU and RAM. Shared Docker host with other workloads; no isolation or absolute fastest-OS claim.",
            "kolibri": "Floppy image size only. Graphical 32-bit OS: no comparable serial-shell timing or memory result.",
        },
        "images": {name: image_metadata(name, spec) for name, spec in SYSTEMS.items()},
        "results": {name: {"samples": [], "ram_probes": []} for name in args.systems},
    }
    for sample in range(args.samples):
        names = list(report["results"])
        names = names[sample % len(names):] + names[:sample % len(names)]
        for name in names:
            result = run_guest(name, args.ram, sample)
            report["results"][name]["samples"].append(result)
            print(name, args.ram, sample, result["status"],
                  result.get("boot_to_verified_shell_ms", result.get("error")), flush=True)
    for name, result in report["results"].items():
        complete = [sample for sample in result["samples"] if sample["status"] == "ok"]
        if len(complete) == args.samples:
            result["boot_ms"] = summary([sample["boot_to_verified_shell_ms"] for sample in complete])
            result["echo_ms"] = summary([latency for sample in complete for latency in sample["echo_roundtrip_ms"]])
            result["external_echo_ms"] = summary([
                latency for sample in complete for latency in sample["external_echo_roundtrip_ms"]])
            result["qemu_rss_kib"] = summary([sample["qemu_host_rss_kib"] for sample in complete])
        for ram in args.probe_ram:
            probe = run_guest(name, ram, "probe")
            result["ram_probes"].append(probe)
            print(name, ram, "probe", probe["status"], probe.get("error", ""), flush=True)
    capture_transcripts(report)
    args.output.write_text(json.dumps(report, indent=2) + "\n")
    if any(sample["status"] != "ok" for result in report["results"].values()
           for sample in result["samples"]):
        raise SystemExit("Incomplete comparison; failed boots retained in the report and logs")
    print(f"Raw measurements: {args.output}")


if __name__ == "__main__":
    main()
