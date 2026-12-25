# Upstream jq on Minik

This port builds **jq 1.8.2**, the complete **Oniguruma 6.9.10** library
(including Unicode tables and all default encodings), and jq's bundled
decNumber. These are build dependencies, not placeholder runtime packages.
Nothing is embedded into the nearly full RAMFS.

`sources.json` pins official release URLs and SHA256 digests. The Oniguruma
digest is from the official `onig-6.9.10.tar.gz.sha256` release asset.
`tools/jq-sources.py` verifies downloaded and cached bytes before extraction,
rejects absolute/traversing paths, symlinks, devices and duplicate members,
and permits only hardlinks to ordinary files in the same archive.
The verified original archives remain in `build/ports-jq/downloads`, including
all upstream corresponding source and license notices. Keep those archives,
`sources.json`, `build.json`, both patches and the platform source alongside
any distributed binary. The build also retains both upstream COPYING files.
No publisher key, public catalog, or signed publication is involved here.

Use the existing native ARM builder; no amd64 container emulation:

```sh
python3 tools/jq-sources.py
docker run --rm --pull=never --network none -e CARGO_BUILD_JOBS=2 \
  -v "$PWD:/work" minik-storage-dev bash -c 'python3 tools/jq-build.py'
python3 tools/test-jq-port.py
```

The source preparation command intentionally refuses to overwrite extracted
source trees. Builds independently re-extract the verified archives into
private temporary directories, normalize only the recorded decContext CRLF
files and apply both recorded patches. Release lexer
and parser C files are used, so flex/bison are not guest/build prerequisites.
Build parallelism is bounded to two compilers.

The only link inputs are Minik's original `crt0.o`, `libminikc.a`, upstream
objects, the single-thread dtoa context and compiler support (`libgcc`).
`-nostdinc` and `-nostdlib` prevent accidental Linux headers/startup/libc.
Code uses real SysV x86-64 binary64/SSE2, no AVX, and Minik's int80 ABI through
the libc; it requires the independent per-task FPU checkpoint.

Minik jq is a **single-thread executable**, not a pthread-compatible library.
Its decimal/dtoa caches are process-local, and hash initialization uses actual
native entropy; entropy failure is fatal rather than a fake time/random
success. Regular expressions, captures/backreferences and decNumber are not
disabled. Optional libm functions are enabled only when exported by Minik libc;
upstream's unavailable-function errors remain for the others. `now` uses real
native UNIX_TIME64 with whole-second precision; UTC gmtime is supported.
Microsecond gettimeofday, local timezone conversion and general strftime are
not advertised. The upstream strptime fallback retains numeric-date parsing,
but rejects `%z`/`%Z` without pretending to have a timezone database/offset field.
Decimal traps abort with an explicit error rather than fake POSIX SIGFPE delivery.
Oniguruma's input-sized capture-number map uses bounded heap allocation and
frees it on all paths instead of overflowing the 64 KiB stack.

On successful link, `build/ports-jq/measurement.json` records the actual stripped
artifact size/digest, unique PT_LOAD pages, exact source/build/patch/libc/startup
digests and compiler version. It explicitly leaves native allocations unknown
and native tests unrun until measured in a real guest. Stripping is checked
against the debug ELF's entry, permissions, addresses and every PT_LOAD byte.
Do not treat these build results as native-runtime acceptance.

The current stripped native artifact is 704384 bytes and 172 load pages after
the exact-pow libc checkpoint. The earlier 700288-byte/171-page artifact and
its digest are superseded. The libc includes selected MIT musl 1.2.5 math
sources; their corresponding source remains under `user/c/upstream/musl-math`,
and the build retains their COPYRIGHT and source manifest beside both binaries.
V4 package artifacts now use bounded verified streaming up to 1 MiB, with
independent readback and a 64 KiB workspace; buffered HTTP and v3 retain
256 KiB limits. The 2 MiB disk-file capacity, 512 process-frame quota and
128 MiB guest budget remain unchanged. Native acceptance and disk-only
installation passed on a serialized single-CPU 128 MiB native guest. CPUs 2/4
have not been run. Native result/heap JSON files bind evidence to the actual
distribution/profile digests and harness; build-time reports alone still do
not imply runtime acceptance.
The independent TLS wire ceiling remains 1 MiB including requests, handshake
and records: a nominal 1 MiB body necessarily exceeds it. A signed size within
the catalog bound is not a promise that HTTPS transport will succeed.
`tools/test-pkg-tls-budget.py` executes the actual portable MbedTLS bridge on
the host: unchanged wire-budget/receive rejection, incremental SHA-256 known
vector and the real jq digest. This is not a native TLS handshake/install proof.
`tools/jq-build.py --profile` produces a separate instrumented upstream binary
under `build/ports-jq/profile`; exit/abort report real native heap pages and
live/peak rounded block payload bytes, not a Linux reference estimate.
`tools/jq-native.py --iso <private-built-iso> --foundations-ready --cpus 1`
is the explicit native acceptance harness. It creates private v4 fixtures and
disks only, checks Unicode captures/backreferences, decimal/float behavior,
argv/files/stdin/pipelines, exact reported exit statuses, malformed input,
bounded OOM/frame recovery and durable redirected output after a read-only reboot.
Do not supply the readiness flag until the coordinator permits heavy guests.
`tools/pkg-jq-native.py --foundations-ready --cpus 1` builds an isolated
test-trust ISO with an ephemeral key and checks real large-artifact HTTPS
install/run, quoted/empty arguments, offline health, corruption/truncation/ELF
and permissions rejection, cleanup of a full-sized stage, published-intent
preservation/reboot recovery, and oversized v3 rejection. It never uses the
production publisher key or updates the public catalog.
It also requires the exact-1-MiB HTTPS fixture to fail with the existing TLS
budget error, remove its unpublished stage, preserve receipts/no intent,
and return process pages to baseline.
The measured profile heap retains 191/192/191 pages for `1`, an array of
1000 integers, and a Unicode backreference; peak rounded block payload is
607312/609472/607696 bytes respectively. These are actual native allocator
measurements, separate from the ELF's 172 loaded pages, not whole-process peak
or Linux proxy estimates. Bounded OOM returns exactly to the frame baseline.
