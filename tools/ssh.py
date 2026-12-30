#!/usr/bin/env python3
"""Disposable local OpenSSH interoperability, optionally on real Minik/QEMU.

Run inside the SSH build container with /opt/libssh2 and openssh-server:
  python3 tools/ssh.py --host
  python3 tools/ssh.py --guest --build-guest
No production ISO, data disk, root manifest, or source file is modified.
"""
import argparse
import base64
import hashlib
import os
from pathlib import Path
import platform
import re
import runpy
import shutil
import socket
import subprocess
import time

from smoke import Minik, ROOT, contains, free_pages

WORK = ROOT / "target/ssh-fixtures"
BACKEND = ROOT / "target/ssh-backend"
GUEST = ROOT / "target/ssh-guest"


def run(*args, **kwargs):
    return subprocess.run(list(map(str, args)), check=True, **kwargs)


def host_prefix():
    return [] if platform.machine() == "x86_64" else ["qemu-x86_64", "-L", "/usr/x86_64-linux-gnu"]


class Server:
    def __init__(self, kind="ecdsa", cipher=None, signatures=None):
        WORK.mkdir(parents=True, exist_ok=True)
        key = WORK / f"hostkey-{kind}"
        if not key.exists():
            run("ssh-keygen", "-q", "-t", kind, "-b", "256" if kind == "ecdsa" else "3072",
                "-N", "", "-f", key)
        self.pin = hashlib.sha256(base64.b64decode(key.with_suffix(".pub").read_text().split()[1])).hexdigest()
        if subprocess.run(["id", "minikssh"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL).returncode:
            run("useradd", "-M", "-s", "/bin/sh", "minikssh")
        # Disposable container account, never the developer's host account.
        run("chpasswd", input=b"minikssh:Minik-ssh-fixture-only\n")
        runtime = Path("/run/sshd")
        runtime.mkdir(exist_ok=True)
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            self.port = sock.getsockname()[1]
        config = WORK / "sshd_config"
        config.write_text(f"""Port {self.port}
ListenAddress 127.0.0.1
HostKey {key}
PidFile {WORK / 'sshd.pid'}
PasswordAuthentication yes
KbdInteractiveAuthentication no
PubkeyAuthentication no
UsePAM no
PermitEmptyPasswords no
PermitRootLogin no
AllowUsers minikssh
AllowTcpForwarding no
X11Forwarding no
PermitTunnel no
LogLevel VERBOSE
""")
        if cipher:
            config.write_text(config.read_text() + f"Ciphers {cipher}\n")
        if signatures:
            config.write_text(config.read_text() + f"HostKeyAlgorithms {signatures}\n")
        self.log = (WORK / f"sshd-{kind}.log").open("w+")
        self.process = subprocess.Popen(["/usr/sbin/sshd", "-D", "-e", "-f", str(config)],
                                        stdout=self.log, stderr=subprocess.STDOUT)
        deadline = time.monotonic() + 5
        while True:
            if self.process.poll() is not None:
                self.log.seek(0)
                raise AssertionError(self.log.read())
            try:
                with socket.create_connection(("127.0.0.1", self.port), timeout=0.1):
                    break
            except OSError:
                if time.monotonic() >= deadline:
                    raise
                time.sleep(0.05)

    def close(self):
        self.process.terminate()
        self.process.wait(timeout=5)
        self.log.close()


def host_tests(server):
    run("make", "-s", "-C", ROOT / "user/ssh", f"OUT={BACKEND}")
    binary = BACKEND / "host-fixture"
    run("x86_64-linux-gnu-gcc", "-O2", "-ffunction-sections", "-fdata-sections", "-no-pie",
        "-Wl,--gc-sections", ROOT / "user/ssh/host-fixture.c", BACKEND / "libminik_ssh.a", "-o", binary)

    def execute(command, password="Minik-ssh-fixture-only", pin=None, **kwargs):
        return subprocess.run([*host_prefix(), str(binary), str(server.port), "minikssh", password,
                               pin or server.pin, command], stdout=subprocess.PIPE,
                              stderr=subprocess.PIPE, timeout=40, **kwargs)

    good = execute("printf SSH_NATIVE_OK; printf SSH_STDERR_OK >&2; exit 7")
    assert good.returncode == 7, good.stderr
    assert good.stdout == b"SSH_NATIVE_OK", good.stdout
    assert b"SSH_STDERR_OK" in good.stderr and b"SSH_FIXTURE_RESULT=7" in good.stderr, good.stderr
    bad_pin = execute("printf MUST_NOT_RUN", pin="00" * 32)
    assert bad_pin.returncode == 255 and b"SSH_FIXTURE_RESULT=-1001" in bad_pin.stderr, bad_pin.stderr
    assert b"MUST_NOT_RUN" not in bad_pin.stdout
    bad_password = execute("printf MUST_NOT_RUN", password="incorrect")
    assert bad_password.returncode == 255 and b"SSH_FIXTURE_RESULT=-18" in bad_password.stderr, bad_password.stderr
    large = execute("head -c 262145 /dev/zero")
    assert large.returncode == 255 and b"SSH_FIXTURE_RESULT=-1003" in large.stderr, large.stderr
    killed = execute("kill -TERM $$")
    assert killed.returncode == 255, killed.stderr
    timeout = execute("sleep 35")
    assert timeout.returncode == 255 and b"SSH_FIXTURE_RESULT=-1002" in timeout.stderr, timeout.stderr
    rsa = Server(kind="rsa", cipher="aes256-ctr")
    try:
        result = subprocess.run([*host_prefix(), str(binary), str(rsa.port), "minikssh",
                                 "Minik-ssh-fixture-only", rsa.pin, "printf SSH_RSA_AES256_OK"],
                                stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=40)
        assert result.returncode == 0 and result.stdout == b"SSH_RSA_AES256_OK", result.stderr
    finally:
        rsa.close()
    legacy = Server(kind="rsa", signatures="ssh-rsa")
    try:
        result = subprocess.run([*host_prefix(), str(binary), str(legacy.port), "minikssh",
                                 "Minik-ssh-fixture-only", legacy.pin, "printf MUST_NOT_RUN"],
                                stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=40)
        assert result.returncode == 255 and b"MUST_NOT_RUN" not in result.stdout, result.stderr
    finally:
        legacy.close()
    print("PASS host: exec, stdout/stderr, exit 7, wrong pin/password, output bound, signal, deadline, RSA-SHA2/AES256, SHA1-only rejection")


def build_guest():
    """Create a disposable source overlay using the actual parent integration.

    The real user/build.rs, user/src/lib.rs, kernel and manifests are untouched.
    Existing stripped baseline executables are reused; only SSH/kernel rebuild.
    """
    source = GUEST / "source"
    if source.exists():
        shutil.rmtree(source)
    source.mkdir(parents=True)
    for name in ("user", "abi", "kernel"):
        shutil.copytree(ROOT / name, source / name, ignore=shutil.ignore_patterns("build.log"))
    (source / "apps").symlink_to(ROOT / "apps", target_is_directory=True)
    (source / "Cargo.toml").write_text("""[workspace]
members = ["abi", "user", "kernel"]
resolver = "2"
[profile.release]
panic = "abort"
opt-level = "s"
codegen-units = 1
""")
    shutil.copyfile(ROOT / "Cargo.lock", source / "Cargo.lock")
    embedded = GUEST / "embedded"
    shutil.copytree(ROOT / "target/x86_64-unknown-none/release/embedded", embedded, dirs_exist_ok=True)
    env = dict(os.environ, CARGO_TARGET_DIR=str(GUEST / "cargo"))
    env["CARGO_TARGET_X86_64_UNKNOWN_NONE_RUSTFLAGS"] = (
        f"-C link-arg=-T{ROOT}/user/linker.ld -C relocation-model=static -C code-model=small -C no-redzone=yes")
    needed = ["ssh", *[name for name in re.findall(r'executable!\("([^"]+)"\)',
              (source / "kernel/src/fs.rs").read_text()) if not (embedded / name).exists()]]
    with (GUEST / "build.log").open("w") as log:
        run("cargo", "build", "--offline", "--release", "--target", "x86_64-unknown-none",
            "-p", "minik-user", *[arg for name in needed for arg in ("--bin", name)],
            cwd=source, env=env, stdout=log, stderr=subprocess.STDOUT)
        for name in needed:
            binary = GUEST / "cargo/x86_64-unknown-none/release" / name
            run("x86_64-linux-gnu-objcopy", "--strip-all", binary, embedded / name)
        env["MINIK_USER_DIR"] = str(embedded)
        env["CARGO_TARGET_X86_64_UNKNOWN_NONE_RUSTFLAGS"] = (
            f"-C link-arg=-T{ROOT}/kernel/linker.ld -C relocation-model=static -C code-model=kernel -C no-redzone=yes")
        run("cargo", "build", "--offline", "--release", "--target", "x86_64-unknown-none",
            "-p", "minik-kernel", cwd=source, env=env, stdout=log, stderr=subprocess.STDOUT)
    iso_root = GUEST / "iso"
    boot = iso_root / "boot/limine"
    boot.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(GUEST / "cargo/x86_64-unknown-none/release/minik-kernel", iso_root / "boot/minik")
    shutil.copyfile(ROOT / "boot/limine.conf", boot / "limine.conf")
    for name in ("limine-bios.sys", "limine-bios-cd.bin", "limine-uefi-cd.bin"):
        shutil.copyfile(Path("/opt/limine") / name, boot / name)
    shutil.copyfile("/opt/libssh2/COPYING", iso_root / "LIBSSH2-LICENSE.txt")
    shutil.copyfile("/opt/mbedtls/LICENSE", iso_root / "MBEDTLS-LICENSE.txt")
    shutil.copyfile(ROOT / "user/ssh/NOTICE", iso_root / "SSH-NOTICE.txt")
    run("xorriso", "-as", "mkisofs", "-quiet", "-b", "boot/limine/limine-bios-cd.bin",
        "-no-emul-boot", "-boot-load-size", "4", "-boot-info-table", "--efi-boot",
        "boot/limine/limine-uefi-cd.bin", "-efi-boot-part", "--efi-boot-image",
        "--protective-msdos-label", iso_root, "-o", GUEST / "minik.iso")
    run("/opt/limine/limine", "bios-install", GUEST / "minik.iso", stdout=subprocess.DEVNULL)
    blank, disk = GUEST / "blank.img", GUEST / "data.img"
    blank.unlink(missing_ok=True)
    disk.unlink(missing_ok=True)
    runpy.run_path(str(ROOT / "tools/disk-image.py"))["provision"](blank, version=3)
    vm = Minik(iso=GUEST / "minik.iso", disk=blank, network=False, cpus=2)
    try:
        vm.until("minik> ", timeout=60)
        vm.halt()
    except Exception:
        (GUEST / "provision.log").write_bytes(vm.transcript)
        raise
    finally:
        vm.close()
    runpy.run_path(str(ROOT / "tools/upgrade-image.py"))["upgrade"](
        blank, disk, version=5, additions=[f"/data/ssh={embedded / 'ssh'}"])


def guest_tests(server):
    production = ROOT / "build/minik.iso"
    original = hashlib.sha256(production.read_bytes()).digest()
    vm = Minik(iso=GUEST / "minik.iso", disk=GUEST / "data.img",
               capture="ssh-native-test.pcap", cpus=2)
    try:
        vm.until("minik> ", timeout=60)
        contains(vm.command("/data/ssh --help"), "mandatory trusted host-key")
        vm.command("write /data/password Minik-ssh-fixture-only")
        vm.command("write /data/bad-password incorrect")
        prefix = f"/data/ssh -p {server.port} --password-file /data/password --host-key-sha256 "
        good = vm.command(prefix + server.pin + " minikssh@10.0.2.2 -- printf SSH_GUEST_OK", timeout=40)
        contains(good, "SSH_GUEST_OK")
        baseline = free_pages(vm.command("mem"))
        status = vm.command(prefix + server.pin
                            + " minikssh@10.0.2.2 -- 'printf SSH_OUT; printf SSH_ERR >&2; exit 7'", timeout=40)
        contains(status, "SSH_OUT")
        contains(status, "SSH_ERR")
        contains(status, "exit status 7")
        eof = vm.command(prefix + server.pin + " minikssh@10.0.2.2 -- 'cat; printf SSH_STDIN_EOF'", timeout=40)
        contains(eof, "SSH_STDIN_EOF")
        bad = vm.command(prefix + "00" * 32 + " minikssh@10.0.2.2 -- printf MUST_NOT_RUN", timeout=40)
        contains(bad, "host key does not match")
        assert "MUST_NOT_RUN" not in bad
        bad = vm.command(f"/data/ssh -p {server.port} --password-file /data/bad-password --host-key-sha256 "
                         + server.pin + " minikssh@10.0.2.2 -- printf MUST_NOT_RUN", timeout=40)
        contains(bad, "authentication error")
        contains(vm.command(prefix + server.pin + " minikssh@10.0.2.2 -- printf SSH_REPEAT_OK", timeout=40),
                 "SSH_REPEAT_OK")
        assert free_pages(vm.command("mem")) == baseline, "SSH process/session leaked guest pages"
        print("PASS guest: real QEMU SSH exec, stdout/stderr, exit 7, stdin EOF, wrong pin/password, no page leak")
    finally:
        (GUEST / "serial.log").write_bytes(vm.transcript)
        vm.close()
        assert hashlib.sha256(production.read_bytes()).digest() == original, "production ISO changed"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--host", action="store_true")
    parser.add_argument("--guest", action="store_true")
    parser.add_argument("--build-guest", action="store_true")
    args = parser.parse_args()
    if not args.host and not args.guest:
        parser.error("choose --host and/or --guest")
    if ROOT != Path("/work") or not Path("/.dockerenv").exists():
        raise RuntimeError("SSH fixtures create a disposable account; run only inside the Docker /work container")
    if args.build_guest:
        build_guest()
    server = Server()
    try:
        if args.host:
            host_tests(server)
        if args.guest:
            guest_tests(server)
    finally:
        server.close()


if __name__ == "__main__":
    main()
