# Native SSH exec

This is a real Minik ring-3 SSH client: upstream **libssh2 1.11.1** using
**Mbed TLS 3.6.8**, native TCP syscalls and kernel entropy. There is no host
proxy, Linux ABI, external Rust dependency, home-grown cryptography or insecure
verification switch. Exact revisions and licensing are in `NOTICE` and the
Dockerfile. Upstream sources remain unmodified in the build image.

## Usage and trust

```text
ssh --host-key-sha256 HEX --password-file /data/secret -p 22 user@host -- COMMAND...
```

`HEX` is exactly 64 hexadecimal digits: SHA-256 of the SSH **wire-format public
host key**, not the PEM text or an X.509 certificate. Obtain the public host key
through a trusted independent channel. For example, on the trusted server:

```sh
awk '{print $2}' /etc/ssh/ssh_host_ecdsa_key.pub |
  base64 -d | openssl dgst -sha256
```

Pass the digest only. Do **not** establish trust by blindly accepting an
unauthenticated `ssh-keyscan` result. There is no TOFU, automatic key enrollment,
wildcard trust, host-key download, password prompt, or verification bypass.
The host-key signature is verified by upstream SSH/crypto code and the digest
must match **before authentication**.

Authentication is one explicit SSH password attempt. The password file contains
1–256 bytes, with one optional final LF/CRLF removed. Keep it owner-only, e.g.
`control chmod 600 /data/secret`; avoid writing passwords in shell history.
An existing secret can be provisioned directly into a private disposable disk.
The client does not silently select passwords, agent identities, or user keys.
Password buffers and the 768-KiB crypto/session arena are scrubbed on return.
The CLI never accepts the password itself in argv.

The remote command is interpreted by the **server's shell**, as with conventional
SSH exec. Local Minik quoting is honored by the argument-vector API; remaining
arguments after `--` are joined with spaces. Quote the complete remote command
when preserving remote shell syntax:

```text
ssh ... user@host -- 'printf hello; printf problem >&2; exit 7'
```

## Supported boundaries

* SSHv2 single-command exec over IPv4 TCP, hostname resolution via Minik DNS.
* KEX: `ecdh-sha2-nistp256` only.
* Host signatures: `ecdsa-sha2-nistp256`, `rsa-sha2-512`, `rsa-sha2-256`.
* Encryption: `aes128-ctr`, `aes256-ctr`; MAC: `hmac-sha2-256`.
  Algorithms outside these allowlists are not negotiated; no downgrade retry.
* No compression; libssh2 handles SSH framing, rekeying, signatures and packet
  authentication. Mbed TLS handles crypto and CTR-DRBG, seeded exclusively from
  Minik `RANDOM_BYTES`; entropy failure has no fallback.
* Immediate stdin EOF; stream stdout/stderr to local fd 1/2. Remote terminal
  control bytes except CR/LF/TAB, and non-ASCII bytes, are escaped on consoles, not in redirected
  binary output. No PTY allocation or interactive shell: password-only exec is
  the intentionally implemented practical subset.
* A 30-second monotonic session budget, including handshake/authentication and
  command execution; 1-second ACK-bounded native sends, nonblocking receives,
  cooperative yielding. A single native send can extend deadline observation
  by up to one second. DNS/connect run before that budget (connect: 5 seconds).
* 256 KiB combined stdout/stderr, fixed 768-KiB upstream allocator arena,
  128-byte username, 256-byte password and 1,024-byte remote command limits.
  CLI input is additionally constrained by Minik's existing 512-byte argv ABI.
  Output is streamed, so a failed/truncated session can already have emitted
  output. No single program can guarantee transaction rollback on a remote host.
* Remote exit status is propagated; a reported remote exit signal maps to 255.
  Transport/authentication/local failures also exit 255. As in upstream
  libssh2, a peer that cleanly closes without sending an exit-status or
  exit-signal has the library's default status zero; no stronger completion
  receipt is claimed.
* No Ed25519 host keys, SSH certificates/CAs, public-key authentication,
  keyboard-interactive/2FA, password changes, known_hosts parsing, session reuse,
  stdin forwarding, agent, SFTP/SCP, multiplexing, tunnels, port forwarding or
  X11. Servers requiring only those features are rejected, not emulated.
* One active SSH operation per process. SSH's upstream symbols and allocator are
  isolated from Minik's separate HTTPS/TLS configuration, not a shared global
  crypto workspace.

`no-files.c` rejects unreachable upstream key-file/stdio entry points retained
by method tables. It does not expose a successful filesystem compatibility API.
Likewise, unconfigured POSIX socket/select fallback callbacks fail closed.

## Build integration

1. `user/src/lib.rs` exposes `pub mod ssh`.
2. `user/build.rs` invokes `make -s -C ssh OUT=$OUT_DIR/ssh`, checks success,
   add `$OUT_DIR/ssh` to native link search and link `static=minik_ssh`.
   Track `ssh`, `/opt/libssh2`, and Mbed TLS source/header changes with Cargo's
   rerun directives. This uses no additional Rust dependencies.
3. SSH stays **disk-only**, like `cp`: stage/install the stripped `ssh` ELF in
   the command disk package/path. Cargo auto-discovers `user/src/bin/ssh.rs`.
   Do not consume a RAMFS executable/node slot or change the syscall ABI.
4. The Makefile includes `/opt/libssh2/COPYING` as `LIBSSH2-LICENSE.txt`,
   `/opt/mbedtls/LICENSE` as `MBEDTLS-LICENSE.txt`, and this `NOTICE` as
   `SSH-NOTICE.txt` in the ISO and any binary distribution.
5. Rebuild a **separately tagged** build image to obtain the Dockerfile's new
   pinned `/opt/libssh2` source, or use a dedicated test container. Never retag
   a shared running `minik-dev` image implicitly.

The Makefile builds an independent archive and namespaces all global upstream
symbols with `objcopy`. The libssh2 backend's top-level Mbed TLS allocator calls
are routed through its session allocator, because upstream uses both allocator
names for the same context objects. Crypto internals still use the unchanged
upstream buffer allocator. A final Minik ELF has no host libc/dynamic imports.

## Reproducible tests

Inside a disposable build container with `/work` mounted and the pinned
upstreams available:

```sh
python3 tools/ssh.py --host
python3 tools/ssh.py --guest --build-guest
```

The fixtures require `openssh-server`, `ssh-keygen` and, on ARM hosts,
`qemu-x86_64`. Install missing fixture dependencies **only in that container**.
The scripts create a disposable `minikssh` account and a loopback-only OpenSSH
server, so do not run them directly on a developer workstation/server.

The hosted test links the **exact freestanding production archive** behind
host transport/entropy callbacks, checking exec, stdout/stderr, exit 7, bad
pin, bad password, remote signal, output limit and deadline, plus RSA-SHA2 with
AES256-CTR and rejection of SHA1-only host signatures. The guest test builds an offline source overlay that applies the
two integration edits only to copies, stages SSH on a private MinikFSv5 disk,
and runs real x86_64 QEMU native exec and rejection/cleanup tests.

All fixture artifacts live under `target/ssh-*`; packet captures are under
`build/ssh-native-test.pcap`. No production `build/minik.iso`, default data
disk, root Cargo manifest/lockfile, kernel source or shared build target is
modified. `--guest` without `--build-guest` reuses the already built private ISO
and disk. Build logs and the latest serial transcript are retained under
`target/ssh-guest/`.
