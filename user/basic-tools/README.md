# Disk-only basic tools

`make -j2 basic-tools` builds eleven static Minik executables in
`build/basic/bin`: cut, tr, uniq, tee, xargs, printf, env, which, date, du, df.
They are not added to `user/src/bin`, the embedded manifest or RAMFS.
No kernel ABI or process/storage/memory limits are changed.
`make -j2 basic-tools-stage` additionally strips separate distribution copies
into `build/basic/stripped` and writes `build/basic/footprints.json`, verifying
unchanged static PT_LOAD data and permissions. Debug originals are retained.
The footprint lists load pages only, not total process-owned frames.

Build and host checks in the existing ARM image, without pulling or booting:

```sh
docker run --rm --pull=never --network none -v "$PWD:/work" -w /work \
  minik-storage-dev bash -c 'CARGO_BUILD_JOBS=2 make -j2 basic-tools && make check-basic-tools'
```

## Provenance and adaptations

The selected C command algorithms come from sbase commit
`52f075d1fbaea818ae220cf90f800cde38d7fe44`
(`https://git.suckless.org/sbase`). The upstream license is in `sbase/LICENSE`;
per-file notices and the OpenBSD strtonum license remain intact. Existing
pinned Minik sbase headers, UTF tables and allocation/error helpers are reused.
The checkout in ignored `build/basic/sbase-source` is not a build dependency.

cut, tr, uniq, tee and printf retain upstream streaming algorithms. Local fixes
check range/repetition overflow, preserve NUL in tr sets, keep the initial NUL
when squeezing, check formatting/output failures and check tee descriptor
closes. tee handles successful short writes and reports a zero write as an
error; `-i` fails explicitly (no signal-disposition emulation). tr follows the
pinned sbase option/character-class semantics, not GNU tr; its stream decoder
uses the existing sbase replacement-rune policy for malformed UTF-8.
tee creates files with the native fixed mode 0644, not an unsupported 0666
request or a fabricated umask. Native guest checks cover its actual pipe,
file writes and persisted bytes.

printf uses Minik's actual FILE, allocator and integer formatter and the
separately integrated genuine binary64 decimal formatter (`eEfFgG`). Format
reuse, escapes, `%b`, UTF-8 `%c`, integer conversions and positive star
width/precision follow the selected upstream implementation. `%a/%A`, `%n`,
long-double conversions and unsupported formats fail explicitly. Float
parsing remains the shared C-locale binary64 converter; no correctly-rounded
decimal-input claim is made.

env is adapted from sbase: `-i` unsets the actual native environment, `-u` and
assignments use checked native-backed unsetenv/setenv, and commands use
SpawnVector (152) plus known-child wait, not fork/exec. This minimal `b32b424`
integration retains the existing 8-entry/16-byte-key/128-byte-value environment
and does not require extended environment or PTY syscalls. The separately
integrated extended runtime supports 16 entries/32-byte keys, but is not a
dependency of these eleven commands. An empty environment needs an explicit executable path
or a supplied PATH. Spawn errors return 126/127; successful children return
their exit status.

xargs retains sbase's streaming tokenization approach but has a bounded
parser/batcher instead of upstream fork/exec and 10,000-pointer storage.
Supported: `-0`, `-r`, `-t`, `-x`, `-n 1..127`, `-s 1..512`, `-E`.
Default input handles quotes, backslashes, whitespace and empty quoted
arguments; `-0` treats all non-NUL bytes literally. Unterminated quotes,
trailing escapes, embedded NUL without `-0`, invalid UTF-8 and oversized
arguments fail. Batches include argv0 and every terminating NUL in the native
128-entry/512-byte vector budget. Input items are never silently truncated or
discarded on batch rollover. `-I`, `-P`, `-p` and other unsupported options fail.
Children run sequentially and inherit native stdio/environment; raw legacy
command text is only argv0, while decoded argv carries all arguments.
Empty input invokes once unless `-r`. Child errors map to 123, status 255 to
124, and spawn failures to 126/127; native fault/cancel statuses are not POSIX
signals.

which adapts sbase PATH search (including empty components and `-a`) using
real native stat and IDENTITY (128). Parent search permissions are enforced
by stat; owner/primary-group/root execute-bit checks match
`kernel/src/access.rs`. There is no public atomic executable-access syscall,
no supplementary-group DAC, no faccessat stub and no probe-spawning. As with
ordinary which, a reported file can change or fail ELF loading before spawn.
The inherited PATH must exist; native paths are at most 128 bytes.

date adapts sbase's epoch argument handling to native whole UTC seconds (64)
and real gmtime_r. It accepts `-u`, `-d SECONDS` and `+FORMAT`. Supported
directives: `%%`, `%n`, `%t`, `%a`, `%b/%h`, `%Y/%y`, `%m`, `%d/%e`,
`%H/%M/%S`, `%j`, `%w/%u`, `%z/%Z`, `%s`, `%F`, `%T`. Empty formats produce
a newline. Clock setting, non-UTC TZ and other directives fail rather than
fabricating locale/timezone support.

du and df are native Rust tools, not sbase ports. du accepts `-a` or `-s`,
`--`, and multiple paths (default `.`). It uses checked iterative DFS, native
stat/read_dir, path helpers, a 16-level stack and a 128-node visited bound per
operand. Cycles/duplicate nodes, mutation of directory identity, overflow and
traversal errors fail. Output is `N logical-bytes<TAB>PATH`, never allocated
blocks. Directory totals sum actual logical file lengths; empty directories
are zero. No snapshot consistency is promised during concurrent mutation.

df takes no arguments and reports actual storage_info fields:
sectors, mounted, readonly, used_nodes, total_nodes, file_capacity, generation,
error, and checked available_node_slots. Unmounted storage, reported storage
errors or inconsistent counts return failure. No free-block/disk-usage fact
exists in the current ABI: used_nodes is **not** multiplied by file_capacity,
and RAM statistics are never presented as disk capacity.

## Evidence boundary

`make check-basic-tools` compiles the actual Minik C allocator, FILE, formatter,
converter, environment and time modules with renamed symbols and real short
host I/O. It tests UTF-8/NUL streaming, range/format/parser errors, close/zero
write errors, allocation exhaustion, exact batching and child exit mapping.
Host-only spawn/wait and clock/page/identity shims are explicit and never
linked into native binaries. Actual du/df function bodies are additionally
tested with a host filesystem/storage boundary for logical totals, empty
trees, depth/node limits, output errors and honest capacity reporting.

These are host algorithm/runtime tests and static cross-build evidence,
**not guest execution, native storage, native quota, native child lifecycle,
FPU save/restore or end-to-end ABI evidence**.

Separate native smoke checks now pass on serialized 2/4-CPU, 128 MiB guests:
`python3 tools/basic-guest.py --iso PATH_TO_PRIVATE_ISO --cpus 2 --output build/basic/guest`
and the same command with 4 CPUs. Build the stripped artifacts first. The checked
private ISO SHA-256 is
`a5507dc1d52800f2cb885cc3e3fd4bbd93596fa0b64fd7982b7d094a58ae81e6`;
it includes the verified wait/half-close and directional-local-poll foundation,
not a live VM image.

All eleven tools execute genuine files, pipes or native queries. Exact results
cover field selection, ASCII translation with intact UTF-8, adjacent-line
filtering, tee file bytes, quoted xargs batching with real children, integer and
binary64 formatting, empty-environment child spawning, PATH lookup, UTC epoch
formatting and logical file-byte totals. df's sector count matches the actual
private disk length and its available node slots match reported total minus used
nodes. Cut's invalid range and xargs' missing executable retain real nonzero
statuses. Every case returns its exact free-frame baseline, and the shell remains
usable. Per-profile transcripts, ISO/binary hashes and native storage fields are
written to `build/basic/guest`.

The first native tee run rejected its upstream 0666 creation mode with ENOTSUP;
the application now requests the genuinely supported fixed 0644 mode. These are
smoke cases, not complete command compatibility, quota, concurrent filesystem
mutation or FPU context-switch certification. No new capture is claimed.
