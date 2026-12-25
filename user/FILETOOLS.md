# Native file utilities

These are independent native binaries using existing descriptors, cwd, DAC and
namespace syscalls, not POSIX/GNU emulations. All seven tools consume the
committed typed `argv()` vector, preserving quoted spaces and empty arguments
decoded by the shell (128 entries/512 bytes including argv0 and terminators).
Legacy raw `GET_ARGS` remains unchanged for older callers. Paths may be relative.
There is no implicit destination-directory expansion.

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
| `cp [-r] SOURCE NEW_DEST` | Regular-file byte-exact streaming with a 4 KiB buffer. `-r` copies a complete directory tree, including empty directories, to a new root; no merging or overwrite. Preflights sources, paths and per-file capacity. Rejects destination within the source, including relative/dot aliases. |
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
