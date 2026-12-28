# Experimental Mach-O execution

Minik can execute the original macOS `true`, `false`, `echo`, `pwd`, `dirname`,
`basename`, `cat`, `head`, `cut`, `comm` and `paste` in ring 3,
without recompiling them or replacing their application code. This is a
bounded compatibility milestone, not macOS virtualization, general dyld or
an integration of Reef. Notes and other graphical macOS apps do not run.

## Run original macOS commands

On macOS, with Docker running:

```sh
make run-macos
```

At the `minik>` prompt:

```text
/data/mac-true
/data/mac-false
/data/mac-echo hello from the original macOS binary
/data/mac-echo -n no-newline
/data/mac-pwd -P
/data/mac-basename /apps/notes.txt .txt
/data/mac-dirname /apps/notes.txt
/data/mac-echo redirected > /data/result
/data/mac-cat -n /data/result
/data/mac-head -n 1 /data/result
/data/mac-cat /data/result | /data/mac-head -c 5
export POSIXLY_CORRECT=1
/data/mac-echo 'alice:10\nbob:20' | /data/mac-cut -d : -f 1 | /data/mac-paste -s -d , -
unset POSIXLY_CORRECT
/data/mac-comm -12 /data/result /data/result
halt
```

This builds the current kernel, copies these commands from your local `/bin`
and `/usr/bin` without changing their bytes, and tests both
the universal files and extracted x86_64 slices. The extraction selects bytes;
it does not recompile code. No Apple binary, dyld or Apple library is fetched,
committed or distributed. Availability depends on the local binaries' format
and imports: a future macOS version can require features not implemented here,
in which case preparation fails explicitly.

The persistent disk is `build/darwin/macos-data.img`, separate from both the
normal disk and the freestanding demo disk. It contains only the twenty-two original
universal/thin executables, not malformed test fixtures. Existing executable
bytes must match the local originals; otherwise preparation fails without
overwriting the disk. Existing files and user data are retained on repeat runs.
After a macOS upgrade, retain any old disk containing useful data and move it
to a backup filename before preparing a new one. Do not delete user data.
`make darwin-originals` prepares without leaving an interactive VM running.

Imports bind to Minik's own freestanding libSystem subset, not Apple libraries.
`user/darwin/exports.txt` is the authoritative symbol manifest. It includes
stdio, integer/binary64 printf formatting, errno, strings, allocation, getopt,
path helpers, C locale and elementary libm functions. These reuse Minik's C
library with a Darwin platform adapter, not its native `int 0x80` wrappers.
Darwin-compatible FILE prefixes, error/EOF flags and rune tables support inline
stdio/ctype access. Output is unbuffered; buffered `setvbuf` fails explicitly.
Startup uses the current extended environment vector, subject to the 4 KiB
Darwin startup-record limit. Native executable planning, fingerprints, typed
wait statuses and session/controlling-terminal inheritance remain unchanged.
The stack protector receives kernel-provided entropy at process startup and
its failure handler terminates the process. Stack probing checks mapped pages.
Checked string copies terminate with status 127 on an object-bounds violation.
Wide-character input, conversion and collation implement the C/POSIX ASCII
subset only. Non-ASCII input reports EILSEQ; UTF-8 locales are not implemented.

Known weak imports, including `head`'s stack probe, resolve normally. Unknown
symbols, including unresolved weak imports, other libraries, initializers, TLS
and unsupported fixups still fail explicitly. Socket/resolver entry points
return unsupported errors, not successful network results. Original `ls` and
`wc`, `grep` and `sort` remain unsupported; in particular this does not implement libxo, fts,
ACL/xattr APIs, full locale behavior or a general dynamic linker.

### Darwin syscall subset

The BSD syscall class implements exit, read/write, open/close, unlink/chdir/chmod,
PID/parent and UID/GID queries, access, dup/dup2/pipe, fcntl, fsync/ftruncate/lseek,
gettimeofday, anonymous mmap/munmap/mprotect, getattrlist FULLPATH and
stat64/fstat64/lstat64. Paths, descriptors, permissions, jail visibility,
blocking, quotas and memory ownership use the same services as native Minik.
Persistent ftruncate requires a resize-capable V4/V5 filesystem; the legacy V3
command disk reports unsupported, while RAMFS supports resizing.
Darwin `pipe` returns its two descriptors in RAX/RDX. The stat64 layout is
144 bytes, checked against the local SDK; timestamps and allocation counts
are zero because the native filesystem does not retain those fields.
`getcwd` uses Darwin getattrlist, not a fictional getcwd syscall.

Open supports ordinary read/write, append/truncate/create and nonblocking
flags. Creation currently requires mode 0644; exclusive creation and close-on-exec
are not implemented and fail explicitly. Fcntl supports F_GETFD/F_GETFL and
changing O_NONBLOCK, not changing append or close-on-exec state.
Memory mappings are private anonymous regions with address selection, fd -1
and offset zero, with R, RW or RX protection; file-backed, fixed, shared,
PROT_NONE and partial-region operations are not implemented. Lengths round up
to pages. W+X is rejected. Gettimeofday has one-second resolution.
Character conversion and locale selection are C/POSIX only.
Descriptor metadata distinguishes files, FIFO pipes, character devices
(including null devices and PTYs), and inherited local sockets.

The disk-only example uses real `syscall` instructions with Darwin's
`0x02000004` (`write`) and `0x02000001` (`exit`) numbers. Output uses inherited
Minik descriptors, including shell redirection. Successful writes clear carry;
failures set carry and return a positive Darwin errno. Unsupported calls return
`ENOSYS` (78). Native Minik ELF executables keep their original `int 0x80` ABI.

## Freestanding examples

From the project root on your Mac, with Docker running:

```sh
make run-darwin
```

At the `minik>` prompt:

```text
/data/hello
/data/probe
/data/repeat | cat
/data/hello > /data/result
cat /data/result
halt
```

`/data/hello` prints `Mach-O: hello from Darwin syscalls on Minik`.
`/data/probe` exercises Darwin errors, carry and zero-filled writable memory.
`halt` stops the guest; `Ctrl-a x` exits QEMU.

`make darwin` prepares everything without leaving an interactive VM running.
Both targets build the toolchain if needed, restore locked Cargo dependencies
and compile the **current** source into `build/darwin/minik.iso`, with separate
Rust output in `target/darwin/`. They install `hello`, `probe`, `seven` and
`repeat` in `build/darwin/minik-data.img`, execute hello/probe in QEMU before
publishing a new disk, and retain boot evidence in `build/darwin/darwin.log`.
The original ISO and `build/minik-data.img` are not modified.

The Darwin disk persists across runs, including `/data/result`. An existing
valid disk is retained without reformatting or replacing files. If its examples
are missing or differ from the build, preparation fails explicitly. Keep that
disk and choose a new output with `python3 tools/darwin.py --disk NEW_PATH`
inside the toolchain, then boot it with `make darwin-console DISK=NEW_PATH`.
Never delete a disk containing data you need.

`make macho-example` inside the toolchain still produces just the example
binaries under `build/macho/`. GNU assembly and a small explicit Mach-O image
builder make the example reproducible without Apple binaries, SDKs or libraries.

## Acceptance checks

On macOS, `make check-darwin-originals` builds the kernel and tests the actual
local commands in private QEMU disks. Output is compared with host `echo` for
arguments, empty/quoted arguments, escapes and POSIX environment settings.
It checks `true`/`false` status, pipes, broken-pipe diagnostics, redirection,
reboot, unknown imports/libraries, malformed FAT/chained data and exact frame
reclamation. Two deliberately modified data-only fixtures exercise chained
rebases separately; they are not reported as unchanged original binaries.
Logs and host-original hashes are retained in
`build/darwin-originals-{CPUS}.log` and `.json`. Set `CPUS=1`, `2` or `4`.

`make check-darwin-compat` also compares the eight additional commands with their
host counterparts, including line/byte counts, numbering, blank-line squeezing,
visible tabs, multiple files and missing-file status/diagnostics. The suite
includes field/byte/character ranges, sorted-file comparisons,
parallel/serial paste and three-stage original-command pipelines. The temporary
host working directory is represented as `/data`; diagnostic program basenames
are adjusted for the guest's `mac-`/`-x64` filenames.
It checks real pipes, permissions, jail paths, persistence and exact frame
reclamation. A separately compiled, Minik-owned Mach-O probe checks syscall
errors/carry, FILE/stat layouts, allocation, mappings and actual protection/unmap
faults, entropy, descriptor flags
and ABI isolation; this is not presented as an unchanged Apple executable.
Evidence is written to `build/darwin-compat-{CPUS}.log` and `.json`.

After `make darwin`, run the existing guest suite against that ISO:

```sh
docker run --rm --network none -v "$PWD:/work" \
    -e MINIK_TEST_ISO=build/darwin/minik.iso minik-dev make check-macho
```

The checks provision private temporary MinikFS images, execute the binaries
in QEMU, and leave the usual `build/minik-data.img` untouched. Guest evidence
is recorded in `build/macho-test.log`. The checks cover 200 streamed writes
through a bounded shell pipe, output redirection, Darwin errno/carry,
nonzero exit status, zero-fill, malformed files, frame reclamation and reboot.
They also check the persistent-disk preparer's repeat-run preservation and
refusal to replace incompatible data.

## Deliberately narrow format and ABI

- Little-endian x86_64 `MH_EXECUTE`, generic CPU subtype. FAT32 universal files
  select exactly one x86_64 slice with validated bounds/alignment/nonoverlap.
- Freestanding `MH_NOUNDEFS`: up to 16 load commands, `LC_SEGMENT_64` and
  one `LC_UNIXTHREAD` containing `x86_THREAD_STATE64`.
- PIE executables with `MH_NOUNDEFS|MH_DYLDLINK|MH_TWOLEVEL|MH_PIE`:
  up to 64 commands and 16 segments; `LC_MAIN`, bounded metadata and
  modern `LC_DYLD_CHAINED_FIXUPS` imports-format 1, pointer formats 2/6,
  no bind addends or multiple starts per page. The usual 4 GiB preferred
  image base slides to `0x400000`; PC-relative app instructions stay unchanged.
  The declared dyld path and sole libSystem dependency select the Minik-owned
  runtime rather than loading Apple's dyld/shared cache. Code-signature
  metadata is not authenticated by this experimental OS.
- A bounded no-access `__PAGEZERO` is skipped.
- Page-aligned segments in Minik's existing executable range
  `0x400000..0x1000000`, readable, nonoverlapping, never writable and executable
  at once. Uninitialized memory is zeroed. Entry must lie in file-backed
  executable bytes. Thread-state registers other than RIP are not imported.
- A private nonexecutable stack with argc, argv, environment and an apple
  executable-path vector. `LC_MAIN` receives ordinary main arguments and
  returns through a user-mode trampoline that exits with its return value.
- The runtime has separate RX/RW mappings at `0x01000000`/`0x01010000`;
  applications are never mapped writable and executable simultaneously.
  `__DATA_CONST` retains its declared initial writable protection after fixups.
- The syscall subset above; reads/writes may be short and callers must handle
  that. Other syscall classes and the Minik ABI are unavailable to Mach-O.

ARM64, FAT64, non-PIE dynamic executables, general dylib loading/dyld,
Objective-C/Swift, Foundation/AppKit, `.app` bundles and `.dmg` mounting remain
unsupported. The loader does not translate CPU instructions. Foundation,
Objective-C and a real GUI framework bridge are separate future milestones
before an application such as Notes can be attempted.
