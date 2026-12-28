# Native disk-only sed and awk

This port builds genuine upstream sbase `sed` and mawk `awk`, not command
imitations. `sources.json` pins the vendored archives, versions, commit and
SHA-256 hashes. Builds are offline and reject modified archives. Full upstream
licenses and copyright notices remain in the archives; extracted distribution
notices are in `build/text-tools/licenses`.

`sed` uses musl 1.2.5's genuine TRE POSIX regex engine, including BRE grouping,
backreferences, ERE alternation/intervals, character classes and leftmost-longest
matching. The regex adapter deliberately selects a single-byte C locale:
ASCII classification/case conversion and literal bytes above 127, not installed
Unicode locales. Sbase's upstream UTF-8 transliteration remains unchanged.
String scripts are read directly from memory rather than requiring `fmemopen`
or temporary disk files; file scripts retain the upstream stream reader.
Sbase's supported options are `-n`, `-e`, `-f`, `-E` and `-r`; there is no
`-i` in-place extension.

`awk` uses mawk's own real ERE engine, interpreter, arrays, functions, field
splitting, substitutions, numeric operations and formatted output. It uses
Minik's shared C floating-point formatter and math library. Real pinned musl
x86-64 `setjmp`/`longjmp` assembly is linked with an app-local ABI header for
regex error recovery, not signal emulation. Pipes fail with an explicit runtime
error; `system()` fails explicitly because Minik has no fork/exec shell ABI.
No fake-pipe, signal or CLOEXEC implementation is enabled. `systime()` uses
Minik's actual UTC clock. The non-POSIX `mktime()` and `strftime()` extensions
are disabled, with undefined-function errors, because the base C runtime does
not implement their timezone/formatting contracts. Numeric locale is C.

The input buffer starts at 4 KiB and grows in 4 KiB increments, retaining the
upstream record reader. Upstream's 256 KiB initial buffer needed 65 pages after
Minik malloc's 32-byte header, exceeding the ALLOC_PAGES ABI's 64-page request
limit even for a 14-byte file. Allocation failures now report the requested
byte count and errno. No allocator, kernel or quota changes are required.

## Build and checks

Run from the repository root, using the existing ARM image:

```sh
docker run --rm --pull=never --network none \
  -e CARGO_BUILD_JOBS=2 -v "$PWD:/work" -w /work minik-storage-dev \
  bash -c 'make -j2 -f Makefile -f user/text-tools/text-tools.mk c-text-tools'
docker run --rm --pull=never --network none \
  -v "$PWD:/work" -w /work minik-storage-dev \
  bash -c 'make -j2 -f Makefile -f user/text-tools/text-tools.mk check-text-tools-host'
```

Native binaries are `build/text-tools/dist/sed` and `build/text-tools/dist/awk`.
They are static x86-64 SysV ELF files linked against Minik libc with
`-nostdinc -nostdlib`, SSE2/no AVX, and the unmodified `user/linker.ld`.
There are no Linux headers/libraries in the native build and no embedded
application or kernel ABI changes. The host test binaries use the same patched
upstream engines and adapters, but host libc; these tests are not evidence of
guest execution or native float formatting.

`verify.py` checks native ELF identity, segments, absence of dynamic linkage
and unresolved symbols, no AVX instructions, and filesystem/image-page limits.
Host tests also link mawk against the real `user/c/memory.c` using a bounded
64-page-per-call host backend. An unadapted input-buffer build reproduces the
exact 262,144-byte/65-page/EINVAL failure; the fixed interpreter processes the
same file, formatted sum/trigonometry, and a 64 KiB record successfully.
Disk installation and guest tests must be performed by the integration owner
on a private disk and serialized VM run. Normal Minik limits still apply:
2 MiB per file, 128-byte paths, 47-byte components, 16 descriptors, 64 KiB
stacks and 512 owned frames per process. Large scripts, regexes, records and
arrays can exceed the existing heap/stack budgets; the port does not enlarge
quotas or claim unlimited input.

The exact base `844b2e350c4c4c19fa4bda0caf0eb0562e153f77` lacks `sin`, `cos`,
`atan2` and C floating formatting. Integrate the coordinated numeric-runtime
commit `81f0f5c74c9afb26ac742ba1fd27d2b9649d1b69` before building both tools.
With that runtime, both native builds and ELF checks pass: sed is 82,616 bytes
with 21 mapped image pages, and awk is 169,112 bytes with 60 image pages.
The host suite passes 50 tool executions plus direct TRE and native allocator
contract harnesses.
The selective modern integration uses numerical runtime `101656f` instead of
importing its historical kernel ancestry. Private guests built from
`b32b424db50e29b42c3baafde66c17703c1efb92` plus the userspace deltas pass
real ERE/backreference transformations and awk formatted sums/trigonometry on
2 and 4 CPUs with 128 MiB. Invalid sed scripts and awk syntax return status
1 and 2 respectively, with exact free-frame recovery and unchanged input.
Run `python3 tools/capture-command-ports.py --iso PATH_TO_PRIVATE_ISO --cpus 2 --output build/text-native-2 --tools sed awk --verify-errors`
and repeat with 4 CPUs.
The checked private ISO SHA-256 is
`03f30685e1e049b4f8fbd36d60ff4ca39159b64bf4a59341a28750fdee226ed8`.
This is stable-baseline command evidence, not acceptance of a later composed
Console/PTY kernel or graphical terminal.
