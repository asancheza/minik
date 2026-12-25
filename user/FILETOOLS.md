# Native file utilities

These are independent native binaries using existing descriptors, cwd, DAC and
namespace syscalls, not POSIX/GNU emulations. Arguments are whitespace-separated
under the existing shell rules. Paths may be relative. There is no implicit
destination-directory expansion.

## Disk-only installation

All seven binaries are built by `make image` and stripped/verified by the existing
`stage_user.py`; **none is registered in RAMFS or embedded into the kernel**.
Invoke them as `/data/bin/cp`, `/data/bin/tar`, etc. Short names resolve only in
`/bin` under the current ABI. This avoids seven extra RAMFS nodes: the integrated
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

| Command | Supported behavior |
| --- | --- |
| `cp SOURCE NEW_DEST` | Regular-file byte-exact streaming with a 4 KiB buffer. Refuses every existing destination, including the same inode; checks capacity before creating. |
| `mv SOURCE DEST` | Existing atomic rename, including replacement and same-node no-op. Cross-backend moves fail explicitly; no copy/delete fallback. |
| `rm [-d] PATH` | One file, or an empty directory with `-d`. No recursion or force. Kernel protects root, `/data`, nonempty and referenced directories. |
| `find [PATH]` | Prints the starting path and every descendant in directory order. Iterative traversal, maximum depth 16 and 128 visited nodes; path, permission and resource failures are errors, not omitted subtrees. |
| `diff FILE FILE` | Streaming binary comparison. Reports the first differing one-based byte, left-file line and hex values, or differing EOF/sizes. Exit 0 identical, 1 different, 2 error; not a line-edit/unified patch generator. |
| `hexdump [FILE\|-]` | Streams stdin or a file as 16-byte hex rows plus the final byte offset, including empty input and short pipe reads. No repeated-line compression. |
| `tar -cf ARCHIVE FILE...` | Creates standard uncompressed POSIX ustar, zero or more flat regular members, mode 0644, uid/gid/time zero. Input paths become basenames; duplicate names rejected. Existing archives refused. |
| `tar -tf ARCHIVE` | Validates and lists member names and byte sizes. |
| `tar -xf ARCHIVE -C DIR` | Extracts flat regular members into an existing directory without overwriting. |

`tar` accepts `-` as archive for stdin/stdout and can be piped. Archives are capped
at 2 MiB **including** headers, padding and two end blocks; at most 32 members.
Member names are 1..47 ASCII letters, digits, dots, underscores or hyphens,
excluding `.` and `..`. Directories, nested paths, absolute/traversal paths,
links, devices, GNU/PAX extensions, nonzero prefixes, base-256 sizes,
invalid checksums, incomplete payloads and trailing nonzero data are rejected.
Additional standard zero record padding is accepted within the byte cap.
Creation preflights all sources, names, sizes and destination capacity.
Extraction checks each header, duplicate name and destination capacity before
creating its member; it is streaming, **not transactional**. A later malformed
member, input/output failure or full filesystem can leave earlier/partial files.
Errors are always reported; no truncation is presented as success. No metadata
restoration, compression, recursive archiving or automatic directory creation.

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
