# Native file utilities

These are independent native binaries using existing descriptors, cwd, DAC and
namespace syscalls, not POSIX/GNU emulations. All seven tools consume the
committed typed `argv()` vector, preserving quoted spaces and empty arguments
decoded by the shell (128 entries/512 bytes including argv0 and terminators).
Legacy raw `GET_ARGS` remains unchanged for older callers. Paths may be relative.
There is no implicit destination-directory expansion.

## Built-in listing and text commands

The existing embedded `ls`, `cat`, `grep` and `mkdir` also consume the same
native argument vector. Quote paths/patterns containing spaces, and use `--`
before operands beginning with `-`. Options precede operands, short options
combine, and `--help` prints each command's exact usage. No new ABI or quotas
are needed.

| Command | Supported behavior |
| --- | --- |
| Additional `ls` flags | `-1` prints names without the legacy size suffix; `-d` lists directory operands rather than their contents. `-A` equals `-a` because native directories do not synthesize `.`/`..`. Long aliases: `--all`, `--almost-all`, `--human-readable`, `--reverse`, `--directory`, `--sort=name`, `--sort=size`. Combined short options and `--` retain their existing behavior. `-l` takes precedence over `-1`; nonexistent timestamps are not invented for `-t`. |
| `ls [-lahSr] [--] [PATH...]` | Default remains `/`, one `name[/]  size` line per entry. Directory entries now sort by UTF-8 bytes and hide dot-prefixed names unless `-a`; no synthetic `.`/`..`. `-S` sorts descending logical size, name ascending for ties; `-r` reverses the complete directory order. Operand order is retained; multiple directory operands have `PATH:` headings, and file operands print their given path. `-h` uses IEC units with one truncated fractional digit above bytes. `-l` prints real `type mode uid gid size name[/]`, with octal native mode and numeric owners from `stat`, not invented dates, usernames or link counts. At most 128 visible entries per directory, explicit error rather than truncated success. No recursive listing or snapshot guarantee. |
| `cat [-nbs] [--] [PATH\|-]` | A file or stdin, as before, streamed with a 4096-byte buffer and no line-length limit. `-n` numbers all lines with a six-column number and tab; `-b` numbers only nonempty lines and overrides `-n` regardless of option order. `-s` retains only the first of consecutive empty lines; whitespace-only lines are not empty. Numbering follows squeezing. Missing final newline and binary/terminal-safe output behavior are preserved. |
| `grep [-nivcq] [-e LITERAL]... [--] [LITERAL] [PATH\|-]` | Existing literal byte matching, ASCII-only `-i`, `-n` line numbers and `-v` inversion. `-e TEXT` or `-eTEXT` can repeat, selecting the union of patterns before inversion; with `-e`, the next operand is the input, not another pattern. `-c` prints the selected-line count, not the occurrence count; `-q` suppresses output and returns immediately on a selected line, overriding `-c`/`-n`. An empty pattern matches every line, but empty input has no lines. Line terminators are not pattern content. No regex engine or multiline matching. Lines remain limited to 4096 bytes including newline; unterminated final lines are matched. Exit 0 selected, 1 none (also with `-c`), 2 syntax/input error. |
| `mkdir [-p] [--] PATH...` | Without `-p`, existing directories remain errors. With `-p`, create missing ancestors and accept existing directories, never a file at any component. The native cwd, `.`/`..`, access checks and 128-byte path/47-byte component limits still apply. No recursive deletion, rollback or mode/owner synthesis: a later failure can leave earlier directories. |

`ls`/`cat`/`mkdir` return 0 on success, 1 on VFS/I/O errors, 2 on unknown
options or missing/extra operands; `ls` and `mkdir` continue with later operands after an
operand error. Diagnostics use stderr. Data/name output retains the native
terminal-control filtering (pipes and files receive the actual bytes).
This does not change the shell's separate redirection grammar: redirection
targets still use literal paths without whitespace, as documented in `SHELL.md`.
Quoted spaces are supported in these commands' native argv operands/patterns.

Run `python3 tools/command-flags.py --iso build/minik.iso --cpus 2 4`
after `make image` for focused native fixtures, exact output/status assertions,
stdin/redirection, existing VFS metadata, resource reclamation and stack margins
in disposable private v4 disks.

## Disk-only installation

All seven binaries are built by `make image` and stripped/verified by the existing
`stage_user.py`; **none is registered in RAMFS or embedded into the kernel**.
Invoke them as `/data/bin/cp`, `/data/bin/tar`, etc., or add `/data/bin` to the
shell's `PATH`. This avoids seven extra RAMFS nodes: the integrated
base uses 44/64 nodes and the explorer's 18-file pagination fixture needs 19 more.

With a **stopped private v4 image** (boot a newly provisioned private image once
and halt it to initialize), use the existing offline installer to create a
different image, retaining the source:

```sh
python3 tools/upgrade-image.py build/private-v4.img build/private-tools.img --format 4 \
  --add /data/bin/cp=target/x86_64-unknown-none/release/embedded/cp \
  --add /data/bin/mv=target/x86_64-unknown-none/release/embedded/mv \
  --add /data/bin/rm=target/x86_64-unknown-none/release/embedded/rm \
  --add /data/bin/find=target/x86_64-unknown-none/release/embedded/find \
  --add /data/bin/diff=target/x86_64-unknown-none/release/embedded/diff \
  --add /data/bin/hexdump=target/x86_64-unknown-none/release/embedded/hexdump \
  --add /data/bin/tar=target/x86_64-unknown-none/release/embedded/tar
```

Installation uses eight persistent nodes including the `bin` directory and
requires v3/v4 file capacities for these ELFs. Never modify a running/production
image. `tools/filetools.py` performs this on disposable private v4 images only,
then boots, exercises and reboots the real binaries.
The host harness permits 120 seconds only to observe startup: a private 128 MiB
v4 boot measured 44.7 seconds on the shared ARM host, exceeding the original
30-second host allowance. Tool actions, halt waits, kernel/device deadlines and
resource budgets are unchanged; this is not evidence of a 30-second boot.

| Command | Supported behavior |
| --- | --- |
| `cp [-rRnv] [--] SOURCE NEW_DEST` | Regular-file byte-exact streaming with a 4 KiB buffer. `-r`, `-R`, `--recursive` copy a complete directory tree, including empty directories, to a new root; no merging or overwrite. `-n`/`--no-clobber` explicitly skips an existing destination successfully after source validation; the default still reports it as an error. `-v`/`--verbose` reports a completed copy or explicit skip. Combined short options, `--help` and `--` are supported. Preflights sources, paths and per-file capacity. Rejects destination within the source, including relative/dot aliases. No unsafe `-f` overwrite or pretend archive-metadata preservation. |
| `mv SOURCE DEST` | Existing atomic rename, including replacement and same-node no-op. Cross-backend moves fail explicitly; no copy/delete fallback. |
| `rm [-d] PATH` | One file, or an empty directory with `-d`. No recursion or force. Kernel protects root, `/data`, nonempty and referenced directories. |
| `find [PATH] [FILTERS]` | Iterative traversal, maximum depth 16 and 128 visited nodes. Filters combine with AND: `-name GLOB` (bytewise basename, `*` and `?`), `-type f\|d`, `-size BYTES` (exact), `-size +BYTES` (greater), `-size -BYTES` (less), `-mindepth N`, `-maxdepth N` (0..16). Filtering never skips inaccessible subtrees; explicit maxdepth prunes traversal. |
| `diff FILE FILE` | Streaming binary comparison. Reports the first differing one-based byte, left-file line and hex values, or differing EOF/sizes. Exit 0 identical, 1 different, 2 error; not a line-edit/unified patch generator. |
| `diff -t FILE FILE` | Compares paired line numbers and prints each changed or extra line with `< ` / `> `, including missing-final-newline notices. A line is at most 4096 bytes including newline; NUL input and oversized lines are explicit errors, not equality. Nonprintable bytes are hex-escaped. This is not edit alignment or a unified patch. |
| `hexdump [FILE\|-]` | Streams stdin or a file as 16-byte hex rows plus the final byte offset, including empty input and short pipe reads. No repeated-line compression. |
| `tar -cf ARCHIVE PATH...` | Creates standard uncompressed ustar, regular files and recursive directories (including empty ones), modes 0644/0755, uid/gid/time zero. Input roots become basenames; nested names retain their tree structure. Duplicate names/identities rejected. Existing archives refused. |
| `tar -tf ARCHIVE` | Validates and lists member names and byte sizes. |
| `tar -xf ARCHIVE -C DIR` | Extracts regular files and explicitly archived directories into an existing directory without overwriting or merging. Every nested member must follow its directory member. |

`tar` accepts `-` as archive for stdin/stdout and can be piped. Archives are capped
at 2 MiB **including** headers, padding and two end blocks; at most 32 members.
Member paths are at most 99 bytes in the ustar name field, with 1..47-byte
components of ASCII letters, digits, dots, underscores or hyphens, excluding
`.` and `..`. Directory headers may have one trailing slash and must have size
zero. Absolute/traversal paths, missing directory members, duplicate paths,
links, devices, GNU/PAX extensions, nonzero prefixes, base-256 sizes,
invalid checksums, incomplete payloads and trailing nonzero data are rejected.
Additional standard zero record padding is accepted within the byte cap.
Creation preflights all sources, names, sizes and destination capacity.
Extraction of archive files validates the entire archive and known destination
conflicts before a second streaming pass creates members. Stdin extraction
checks each header, parent, duplicate name and destination capacity before
creating its member. Both are **not transactional**: concurrent modifications,
a later stdin malformation, input/output failure or full filesystem can leave
earlier/partial files and directories.
Errors are always reported; no truncation is presented as success. No metadata
restoration, compression, links or implicit creation of unarchived parents.

Recursive copy and archive creation preflight at most 32 total nodes (directories
count), with depth at most 16 and the unchanged 128-byte syscall path limit.
Directory copies preserve contents and structure, not owners/modes/timestamps.
Free-node and write permissions are still enforced by the kernel during creation;
the ABI exposes no reservation or multi-node transaction. A capacity or permission
failure during creation can leave an explicitly reported partial tree.

Copy/archive commands do not provide exclusive creation or a snapshot against
concurrent namespace/content writers (the ABI has no exclusive-create operation).
They refuse known existing files, check opened source identity/size and never
open with truncate. Use a private destination directory and quiescent sources
when running concurrently. Interrupted/error copies may leave a partial new
file; remove it explicitly before retrying.

RAMFS remains 64 nodes with 4 KiB files; these binaries cost no RAMFS nodes.
Persistent v3/v4 files remain 2 MiB; directory nodes and
archive overhead also consume the existing budgets. Persistent `mv`/`rm` need
an explicitly provisioned v4 image; legacy formats retain their existing rules.
No optional original application or public package payload is changed.
