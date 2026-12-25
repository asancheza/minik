# Genuine Minik editor ports

These are the real upstream kilo and GNU nano editing implementations, not
aliases for Minik's native `edit`. Both are disk-only static x86_64 executables.
The embedded RAMFS, original eleven package assets and catalog are untouched.

`manifest.json` pins kilo commit
`323d93b29bd89a2cb446de90c4ed4fea1764176e` and the complete official GNU nano
9.4 tarball by SHA-256. `prepare.py` verifies the bytes and applies the included
zero-fuzz platform patches. The full nano archive is corresponding source,
including its license and build-system sources; `patches/`, `nano-config.h`,
the backend and the Make recipe complete the modified corresponding source.
Distribute this directory and the required `user/c` runtime sources and Minik
build/linker recipe alongside binaries, or provide a GPL-compliant source offer.
Kilo's BSD-2-Clause notice is in `upstream/KILO-LICENSE`; nano's GPLv3 text is in
`upstream/NANO-COPYING`. Preserve these notices in binary distributions.

## Build

From this private checkout, using the existing ARM image:

```sh
docker run --rm --pull=never --network none -e CARGO_BUILD_JOBS=2 \
  -v "$PWD:/work" minik-storage-dev bash -c 'make -j2 c-editors'
```

Debug executables are `target/x86_64-unknown-none/release/{kilo,nano}`.
Separate stripped distribution files are `build/editors/dist/{kilo,nano}`.
The build checks ELF machine/type, absence of dynamic loading, writable-executable
segments, and the 512-owned-frame budget. The shared allocator caps retained
heap pages at 384 (1.5 MiB). This is a cap, not a measured editing working set.
The window backend has a 23,040-byte static staged grid, at most four allocated
windows, and a 512-byte bounded formatting buffer; it never allocates a full
screen transcript. Screens must be 20..120 columns and 5..48 rows.

The build requires the common C runtime, native terminal 198/200/201, and real
truncate/sync 232/233. No Linux libc, dynamic interpreter, guest compiler, POSIX
signals, invented terminal state or fabricated filesystem metadata is linked.

## Terminal and supported features

The UART passes ANSI to the external terminal; Minik has no screen-size query.
The editor backend saves the actual native mode with 200, switches to raw with
198, uses blocking reads or deadline reads with 201, and restores the saved mode.
Screen dimensions come from bounded genuine ANSI cursor-position replies. An
external terminal without DSR support fails explicitly instead of pretending
to be 80x24. Automated guests need a real terminal emulator with a configured
grid and actual replies. Host PTY tests are not evidence for Minik syscalls.

Nano uses a real small ASCII window backend rather than ncurses/terminfo:
window cells, attributes, cursor positioning, staging, redraw and scrolling
are implemented. Nano's upstream raw CSI/SS3 decoder handles keys. It supports
editing, open/save, movement, literal search/replace, cut/paste and prompts.
The upstream tiny configuration disables color syntax, multibuffer, nanorc,
spell/formatter tools, history, help texts, mouse, UTF-8 and suspension.
The Minik patch additionally removes regex and temporary-file integrations.
It does not advertise ncurses capabilities or implement fake signal handlers.
Tiny nano's omitted fsync is restored: neither editor clears its dirty state
or reports a successful save until native sync and close succeed.

Kilo uses Ctrl-S to save, Ctrl-Q to quit, Ctrl-F to search; repeated Ctrl-Q
discards unsaved changes. Nano uses Ctrl-O to save, Ctrl-X to quit, Ctrl-W to
search and Ctrl-C to cancel a prompt. Ctrl-D in native raw mode is a byte, not
EOF. No POSIX signal delivery is promised.

## Evidence

`make check-editors-host` compiles the genuine patched sources with a test-only
real POSIX PTY adapter, exercises actual screen bytes and saved file bytes,
and checks unsaved quit. The adapter is never part of a guest executable.
Native guest editing, deadline/EOF, permissions/quotas and private v4 reboot
persistence remain separate required integration checks; host checks cannot
establish them.
