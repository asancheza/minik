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
`sources.json`, `build.json`, `minik.patch` and the platform source alongside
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
private temporary directories and apply the recorded patch. Release lexer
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
upstream's unavailable-function errors remain for the others. POSIX wall-clock,
timezone and locale capabilities are not advertised. `now` explicitly reports
that Minik has no wall clock instead of returning `-1` as a successful timestamp.

On successful link, `build/ports-jq/measurement.json` records the actual stripped
artifact size/digest, unique PT_LOAD pages, exact source/build/patch/libc/startup
digests and compiler version. It explicitly leaves native allocations unknown
and native tests unrun until measured in a real guest. Stripping is checked
against the debug ELF's entry, permissions, addresses and every PT_LOAD byte.
Do not treat these build results as native-runtime acceptance.

The existing 256 KiB signed-artifact/HTTP workspace, 2 MiB disk-file capacity,
512 process-frame quota and 128 MiB guest budget remain unchanged. A native
artifact that exceeds package limits needs a coordinated verified-streaming
implementation; raising a constant or calling the build dependencies runtime
programs is not a solution. Native acceptance and disk-only installation are
pending the merged libc, argv/env shell startup and per-task FPU foundations.
`tools/jq-native.py --iso <private-built-iso> --foundations-ready --cpus 1 2 4`
is the explicit native acceptance harness. It creates private v4 fixtures and
disks only, checks Unicode captures/backreferences, decimal/float behavior,
argv/files/stdin/pipelines, exact reported exit statuses, malformed input,
bounded OOM/frame recovery and durable redirected output after a read-only reboot.
Do not supply the readiness flag until the coordinator permits heavy guests.
