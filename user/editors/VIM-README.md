# Genuine native Vim for Minik

This is upstream **Vim 9.1.0000**, not a vi imitation or Linux executable.
The official `vim/vim` tag archive is pinned by SHA-256
`8d2a74e358be9cf260174e15e2e29dba4773f2670718b5bf728db6f54b90e25d`.
`vim-prepare.py` verifies the complete archive before extraction and applies
checked, Minik-only source transformations. No autoconf host probes are used:
`vim-config.h` selects upstream tiny, no GUI/interpreters/Unix backend.
`os_minik.c` implements the platform against the real Minik C ABI and the
existing editor ANSI/DSR adapter. Nothing is embedded in RAMFS or published.

## Build and run

Acquire source explicitly before running the offline ARM-native build image:

```sh
python3 user/editors/vim-prepare.py
docker run --rm --pull=never --network none -e CARGO_BUILD_JOBS=2 \
  -v "$PWD:/work" minik-storage-dev bash -c 'make -j2 c-vim'
```

Debug output is `target/x86_64-unknown-none/release/vim`; the separate stripped
file and unmodified upstream license are `build/vim/dist/{vim,VIM-LICENSE}`.
The executable is a static x86_64 ET_EXEC linked with `user/linker.ld`,
`user/c/crt0.S` and `libminikc.a`, without Linux libc or a dynamic loader.

With Vim on a private disk, invoke
`/data/vim -u NONE -i NONE -T ansi /data/example.txt`.
Press `i` to insert, Escape to return to normal mode, `:wq` to save and quit,
or `:q!` to discard. `/text` searches; `:e /data/*.txt` expands filenames using
real directory entries. Command-line argument wildcards are literal.
The runtime/help tree is not installed; `-u NONE -i NONE` avoids requiring it.

The terminal must answer genuine ANSI cursor-position requests. Initial size
comes from the external grid, never fabricated dimensions. The adapter accepts
20..120 columns and 5..48 rows. No DSR produces an explicit failure and restores
the native terminal mode. `:mode` re-queries size; changing the external
terminal size is unavailable.

## Deliberately unavailable features

Minik is not configured as Unix. There are no signals, forked Vim shells,
filters, subprocess integrations, suspension, GUI, title/icon changes, mouse
input, interpreters, ncurses or terminfo. Unsupported platform requests report
errors rather than pretending to succeed.

Disk swap and recovery are disabled: they require atomic exclusive-create and
filesystem timestamps that this ABI does not provide. `:set swapfile` reports
an error. Write-backups default off; unsupported exclusive-create requests are
not emulated by unsafe check-then-create. Native saves use actual truncating
open, writes, fsync and close; failures do not clear the dirty buffer.
Creation explicitly uses Minik's fixed 0644 mode. Existing modes are retained.
Size-based changed-file checks remain; same-size external changes cannot be
detected without native timestamps. ASCII editing is verified; upstream
multibyte code remains compiled but non-ASCII behavior is unverified.

The original 128 MiB guest and 512-owned-frame limit are unchanged. The shared
allocator still retains at most 384 pages (1.5 MiB), while the much larger Vim
ELF means it cannot actually consume that entire allowance within 512 frames.
Native allocation failures remain errors. The focused small-file proof fits;
large-file capacity and actual peak heap are not measured. The 128 KiB
`maxmem` defaults bound Vim's memfile cache, not its total heap.
The roughly 1 MiB ELF exceeds the existing 256 KiB signed-artifact cap.
No package publication or transport-limit increase is included; the 2 MiB
native disk-ELF limit is sufficient for this proof.

The final GCC 12 stripped ELF measures **1,004,080 bytes**, with
**1,019,550 PT_LOAD bytes / 250 loaded pages** in three separate R-X, R-- and
RW- segments. With the existing 24-page stack reserve, ELF plus the entire
384-page allocator allowance would total 658 pages, so those individual caps
are not a simultaneous working-set guarantee for Vim.

## Native evidence

Build the private production ISO without starting an interactive VM:

```sh
docker run --rm --pull=never --network none -e CARGO_BUILD_JOBS=2 \
  -v "$PWD:/work" minik-storage-dev bash -c \
  'make -j2 image CPUS=1 ISO=build/vim/minik.iso ISO_ROOT=build/vim/iso'
python3 -m pip install --target build/editors/test-python \
  -r user/editors/test-requirements.txt
docker run --rm --pull=never --network none -e CARGO_BUILD_JOBS=2 \
  -v "$PWD:/work" minik-storage-dev bash -c 'make -j2 check-vim-guest CPUS=1'
```

`tools/vim-guest.py` creates disposable v4 disks only. A real pyte 80x24 grid
computes DSR replies from cursor state. It checks native rendering, insertion,
search cursor position, exact saved `Xalpha\nbeta\n`, shortening to `beta\n`,
dirty-quit refusal/discard, new-file bytes, directory globbing, reboot
persistence, readonly-save rejection with unchanged disk, missing-DSR failure,
restored shell terminal and exact free-frame recovery. It also verifies static
ELF shape, W^X, and identical loadable bytes before/after stripping.
Every transcript is capped at 512 KiB; logs are under `build/vim/`.
Do not use the parent project's disk or interactive VM for these tests.

The complete proof passed serially on the unchanged production kernel at
**128 MiB, CPUs 1/2/4**, in **12.2 / 12.7 / 13.6 seconds** respectively.
Relative `./vim.txt` paths and native new-file 0644 mode also passed.
The existing `make check-editors-host` nano/kilo suite passed unchanged.
No new syscall, guest test-feature, publisher key, user disk or interactive VM
was used. Large files, Unicode, simultaneous Vim processes and actual peak
heap remain unmeasured.

## Distribution and corresponding source

Preserve the unmodified `VIM-LICENSE` next to every binary. Distribute **all
port changes and their source** with every modified binary, following Vim
license section II.2(c): this directory's Vim configuration, preparation and
platform files, `platform.{c,h}`, the required `user/c` runtime, `user/linker.ld`
and the Makefile/build recipe. The verified complete upstream archive is
retained at `build/vim/vim-v9.1.0000.tar.gz`; include it in a corresponding-source
bundle rather than relying on a mutable download URL. `MODIFIED_BY` identifies
the port in `:version` and the intro screen. New standalone adapter code uses
MIT; upstream source transformations retain Vim's license.
