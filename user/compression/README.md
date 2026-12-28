# Native compression commands

These disk-only static Minik executables use **zlib 1.3.1**, its upstream
`test/minigzip.c`, and upstream MiniZip `miniunz.c`/`unzip.c`/`ioapi.c`.
They are hardened, deliberately limited ports of the upstream example commands,
not GNU gzip or Info-ZIP compatibility implementations. Compression, inflate,
gzip framing, CRC-32, stored/deflated ZIP and ZIP64 parsing are genuine upstream
code. `manifest.json` pins the original source archive and SHA-256;
`minik.patch` marks the upstream changes. Licenses are retained in the archive,
`ZLIB-LICENSE` and `MINIZIP-LICENSE`. Native adapters are MIT-licensed.

## Build

From the repository root, with the existing ARM development image:

```sh
docker run --rm --pull=never --network none \
  -e CARGO_BUILD_JOBS=2 -v "$PWD:/work" -w /work minik-storage-dev \
  bash -c 'make -C user/compression -j2'
```

This builds the original Minik C runtime, verifies/extracts the pinned archive
offline, applies the patch, and cross-compiles with `x86_64-linux-gnu-gcc`.
Only Minik headers, compiler intrinsic headers, native `libminikc.a`, and
compiler `libgcc` are used. Linking is static/freestanding with the existing
`user/linker.ld`, LP64 x86-64/SysV/SSE2, no AVX and no Linux libc.
Outputs in `build/ports-compression/` are `gzip`, `gunzip`, `unzip`, debug
originals and linker maps. `gunzip` is an identical ELF selected by argv[0].
Nothing changes the kernel, image staging, quotas or package publisher.
Install these executables and license files **on disk only**, never embedded.

## Supported commands

```sh
gzip [-cdkft1..9] [--] [files...]
gunzip [-cdkft1..9] [--] [files...]
unzip [-l|-t] [-o] [-d directory] archive.zip
```

`gzip` compresses files to `.gz`, `gunzip` decompresses `.gz` files.
`-d` decompresses, `-c` writes stdout, `-k` keeps input, `-f` permits overwriting
and `-t` validates without writing. With no files, or a `-` operand, stdin/stdout
are used. Levels `-1` through `-9` control compression. Compression to stdout
accepts one operand; decompression to stdout accepts multiple gzip operands and
concatenated members. Unsupported options fail explicitly. Inputs are only
removed after codec success, output closure, and input closure; failed created
outputs are removed. `-f` intentionally cannot restore a preexisting output
after failure. CRC errors, truncated gzip members and non-gzip input fail.
Upstream zlib can ignore trailing non-gzip bytes following a complete member.
No nonexistent filesystem timestamp, ownership or filename is put into the
gzip header.

`unzip -l` lists upstream archive metadata; these are archive facts, not native
filesystem facts. Extraction preserves paths and creates nested directories;
`-d` accepts a relative destination within the current directory. `-t` inflates
and checks sizes/CRC without filesystem changes. Existing files fail unless
`-o` is supplied. Encrypted entries, unsupported compression methods, links
and special files fail. Absolute entry paths, `.`/`..` components, embedded NUL,
foreign separators, drive prefixes and overlong names fail rather than being
silently rewritten. Native files cannot be symlinks. Extracted files use mode
0644 and directories 0755; unavailable file timestamps and permissions are not
restored. On file failure its partial output is removed; earlier successful
entries and created directories remain. Extraction is not archive-atomic.

Native limits are unchanged: 2 MiB input/output per gzip operand/stream and
2 MiB aggregate extracted ZIP content; at most 32 archive entries,
128-byte paths including the terminator and 47-byte components. Output writes
are bounded even for incompressible gzip input or stdout. ZIP directory entries
count against the archive entry limit. Real native filesystem errors (including
node/fd/quota exhaustion) are returned, not disguised as successful extraction.
No fork, exec, signals, CLOEXEC, timestamp shim or new ABI is used.

## Portable checks

```sh
docker run --rm --pull=never -e CARGO_BUILD_JOBS=2 \
  -v "$PWD:/work" -w /work minik-storage-dev bash -c \
  'apt-get update -qq &&
   apt-get install -y -qq --no-install-recommends qemu-user &&
   python3 user/compression/test.py'
```

The package installation is needed only if `qemu-x86_64` is absent. This is a
transient test container, not a change to the shared development image.
`test.py` reuses the actual cross-compiled codec/adapters and native libc
objects with explicitly renamed symbols. Its host-only page/descriptor shim
uses real files, forces 7-byte reads/5-byte writes and injects I/O/close errors.
It checks Python gzip/ZIP interoperability, file deletion/retention, concatenated
gzip, CRC/truncation, traversal/types, nested directories and exact output
limits. Host code and Linux headers never enter the Minik ELFs. It also verifies
static ELF headers and unchanged loadable bytes after stripping.

These tests are **not guest, kernel ABI, PTY/pipeline, native FSv4, quota or FPU
evidence**. Guest integration must be serialized by the owning session; no QEMU
system VM, default disk, publisher key, deployment or publisher was touched.

## Native evidence and historical regression

The independently applicable basic/text/compression source cut retains the
legacy eight-entry C environment and adds only native exclusive creation and
the matching legacy-open archive. Its gzip/gunzip ELFs are 103096 bytes,
25 loaded pages, SHA-256
`215e189e0d8f4b3053240aee93408c9adcf1fd4707852a02cf6eaec9f731d164`;
unzip is 82584 bytes, 20 loaded pages,
`cea639f5b263955025c22ebde7ab0819220ac62f9512d0a12416e3e286893a1b`.
The 66 portable checks and unmodified native error/exclusive-output oracle
pass with 2/4 CPUs and 128 MiB using private ISO
`2a0b500df4b7c7d99fa63de685bf911858ff218e3f8ba23c5e0c466c1ce9a4d0`
(shared runtime `3fb27d160edae087135cbed6d9b51adfba2fa11c`).
Native guest transcripts have SHA-256
`d8a35d52d1e6eaa6791a2a302023c61d7309a6df7c15c5f90c608ecf96825d1c`
and `f06a8a55b0463407653f0fb720a40bf43fb26f45ea6ff0118b0d9237c40d4346`.
The original C examples plus allocation/stdio/OOM/reuse, protected exclusive
creation, persistence and read-only foundation gates also pass both profiles.
This is isolated native-open acceptance, not final ROOT/USB/Linux/physical
Console composition or tmux attachment acceptance. The measurements and
historical integration hashes below describe different linked runtime cuts.

Separate serialized 2/4-CPU, 128 MiB private guests now pass actual stdout
compression/decompression, native shell redirection, gzip integrity, ZIP
listing/inflate/CRC and exact frame recovery. With explicitly granted overwrite,
`gzip -fk`, `gunzip -fk` and `unzip -o` also create real files, preserve/restore
the exact fixtures and extract a nested ZIP member. Inputs retained with `-k`
and the shell remain usable. No public extraction screenshot is claimed.

The extended C runtime now maps exclusive creation to native open flag 32.
Default gzip/gunzip file output and nested ZIP extraction into a fresh destination
pass without `-f` or `-o` in both 2/4-CPU, 128 MiB profiles. Existing names return
`EEXIST` before truncation; no unsafe stat/open sequence is used. Tests put
distinct `protected` contents in each existing output, verify the default command
fails without replacing those bytes, then verify explicit `-f`/`-o` restores the
actual archive data. Extraction remains non-atomic across an archive.
Overwrite flags are explicit permission to replace existing data,
not a silent fallback.

Run `tools/capture-command-ports.py --iso PATH_TO_PRIVATE_ISO --cpus 2 --output build/command-force-2 --verify-file-output`
and repeat with 4 CPUs, using the existing pyte dependency environment. Checked
ISO SHA-256:
`a5507dc1d52800f2cb885cc3e3fd4bbd93596fa0b64fd7982b7d094a58ae81e6`.
Transcripts and genuine terminal-cell records are saved in the chosen build
directory. These are native smoke cases, not full compatibility, quota, recovery
or FPU context-switch certification. No new kernel ABI or limit is implemented
by this port.

`--verify-exclusive-output` additionally requires successful default gzip/gunzip
creation and extraction into a fresh destination, without `-f` or `-o`. It also
runs the existing protected-output and explicit-overwrite checks. This regression
scenario now passes all eleven preceding smoke/overwrite/sentinel groups and
all three independent fresh-output groups, with exact frame recovery.
Its fresh files remain on the private test disk only. These runs use private ISO
SHA-256 `a32fa0ded3e0c303d368d65ab3df52c8ffee32a750d13e3280e00e9613437ba4`,
built from the integrated atomic-open foundation. Transcripts are
`build/atomic-output-{2,4}/guest.log`, with SHA-256
`179ab9addd762e17aabba96282ea808f262318986ee2f8a246ef0ac4815dba96`
(2 CPUs) and
`02d5d8f165d6156f8f871a3cd6b1d13d6ea0757454e96bfa4abbee1e2027b8f1`
(4 CPUs). The compression Makefile tracks the runtime objects as real link
dependencies, so runtime changes rebuild the actual executables.

`--verify-errors` also stages genuine gzip and ZIP fixtures containing exactly
2 MiB + 1 decoded bytes. Native gunzip/unzip must reject them with status 1 and
the expected size-limit diagnostic, leave no partial decoded file, and recover
the exact free-frame baseline. This scenario passes on the corrected private
`c6ce4ab` kernel with 2/4 CPUs and 128 MiB using the modern extended-environment
ELFs; it is not a host-only codec or peak-heap claim.

Measured stripped ELFs are 103096 bytes/25 loaded pages for both gzip and
gunzip (SHA-256 `83920c793eb606ea3602c474d3662090b2c4e746b21787c8ac8ba13554283d67`),
and 82584 bytes/20 loaded pages for unzip
(`c203b53f5bf786833d428dc3046b317aaf5f43d3ec2dc3b630cbad458aa73508`).
These are static, page-separated RX/R/RW executables with no dynamic dependencies.
Per-application peak heap was not measured; exact exit reclamation is not a
claim of maximum working-set certification.

On the selective modern integration's stable `b32b424` baseline, streaming
gzip/gunzip, gzip integrity checks and ZIP listing/integrity pass on private
2/4-CPU, 128 MiB guests. `--verify-errors` additionally checks real nonzero
statuses for malformed gzip/ZIP inputs, exact frame recovery, preserved input
bytes and a subsequently valid ZIP. The private ISO is
`03f30685e1e049b4f8fbd36d60ff4ca39159b64bf4a59341a28750fdee226ed8`.
Those runs do not establish default exclusive creation on `b32b424`; that
requires the corrected composed native open contract and separate
`--verify-exclusive-output` runs. Historical successful creation evidence
above must not be relabeled as modern composed-kernel acceptance.

Before that foundation and adapter were integrated, all preceding groups passed,
but independent fresh gzip/gunzip outputs and fresh ZIP extraction failed with
ENOTSUP while recovering their exact frame baselines. The gunzip input is
produced by genuine native `gzip -c`, not by a host shim; the runner reports all
three failures before failing the scenario.
These regression runs use private ISO SHA-256
`25245fbcb1362e7dcdb1d3b5d10f9b0b9c8c98002e547837a52801b1f27f5113`,
not the historical capture ISO above. Their `guest.log` SHA-256 values are
`1030aa212660f59a723986fd7cda2ae03b0d881950d8d397892a7003b79fdd14`
(2 CPUs) and
`598441017471a74de783912afc1fdcee112e069eb1c098baaa3546eb5e5bfd81`
(4 CPUs), in `build/command-exclusive-all-{2,4}/`.
