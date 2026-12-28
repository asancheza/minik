# Experimental Mach-O execution

Minik can execute a small freestanding x86_64 Mach-O program in ring 3.
This is the first step toward a macOS compatibility layer, not support for
ordinary macOS applications or an integration of Reef.

The disk-only example uses real `syscall` instructions with Darwin's
`0x02000004` (`write`) and `0x02000001` (`exit`) numbers. Output uses inherited
Minik descriptors, including shell redirection. Successful writes clear carry;
failures set carry and return a positive Darwin errno. Unsupported calls return
`ENOSYS` (78). Native Minik ELF executables keep their original `int 0x80` ABI.

## Build and run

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

- Little-endian, thin x86_64 `MH_EXECUTE`, generic CPU subtype, `MH_NOUNDEFS`.
- Up to 16 load commands: `LC_SEGMENT_64` and one `LC_UNIXTHREAD` containing
  `x86_THREAD_STATE64`. A bounded no-access `__PAGEZERO` is skipped.
- Page-aligned segments in Minik's existing executable range
  `0x400000..0x1000000`, readable, nonoverlapping, never writable and executable
  at once. Uninitialized memory is zeroed. Entry must lie in file-backed
  executable bytes. Thread-state registers other than RIP are not imported.
- A private nonexecutable stack with zero argc and null argv/environment/apple
  vectors; argument and environment transfer is not implemented.
- Darwin `write` and `exit` only; writes may be short and callers must handle
  that. Other syscall classes and the Minik ABI are unavailable to Mach-O.

ARM64, fat/universal files, PIE, `LC_MAIN`, unknown load commands, dylibs,
dyld, Objective-C/Swift, Foundation/AppKit, `.app` bundles and `.dmg` mounting
are not supported. The loader fails explicitly rather than pretending that
these applications can run. It does not translate CPU instructions.
