# Filesystem namespace and recovery

The original ABI records and syscall numbers are unchanged. Additive calls are
144 `UNLINK(path_ptr, path_len)`, 145
`RENAME(old_ptr, old_len, new_ptr, new_len)`, 146 `CHDIR(path_ptr, path_len)`,
and 147 `GETCWD(buffer_ptr, capacity)`. They return zero on success except
GETCWD, which returns the byte length and writes no NUL. User Rust wrappers are
`unlink`, `rename`, `chdir`, and `getcwd`. All paths are bounded to 128 bytes,
with components at most 47 bytes. Canonical absolute paths retain their original
validation; relative paths accept `.` and `..`, checking search permission on
each directory before collapsing components. Bare executable names still use
`/bin`; executable names containing `/` use cwd.

Cwd is inherited on spawn, shared by threads, and follows directory renames.
An empty directory held as cwd cannot be removed or replaced (`BUSY`); nonempty
directories return `NOT_EMPTY` (-144). Root and the `/data` mount cannot be
removed or renamed. Rename between RAMFS and `/data` returns `CROSS_DEVICE`
(-145), without copying. Source/destination directory types must agree.
Cycles and subtree paths exceeding the path limit are rejected before mutation.
Parent write/search and all ancestor search permissions are required.

Unlink and replacement rename immediately remove the old name. Open shared
descriptions retain their original node, offset, attributes, contents and
read/write access until the last description reference closes. Their slots
cannot be reused meanwhile; recreating a name therefore gets a different live
node. Inherited descriptors and dup2 share one description. Disk executable
loading keeps its existing filesystem lease through loading, preventing
namespace changes or reuse while disk bytes are being mapped. No live syscall
transaction is cancelled or dropped: the existing process pending-exit path
waits for its job to complete before releasing descriptions, cwd or mappings.
Pure RAMFS resolution and mutation never acquire the disk lease. Absolute RAMFS
paths and `/bin` spawning also bypass it when the caller's cwd is on disk.
Relative resolution acquires the lease only if its cwd or actual traversal uses
`/data`, keeping persistent resolve-and-operate atomic across cooperative waits.

## Explicit v4 opt-in

Normal provisioning still defaults to v3. Original v1 read-only, v2 and v3
images are not modified on mount, nor automatically upgraded. New persistent
unlink/rename require v4 (`FS_VERSION` on v2/v3, `READ_ONLY` on v1).
RAMFS does not require a disk.

```
python3 tools/disk-image.py --format 4 build/private-v4.img
python3 tools/upgrade-image.py SOURCE NEW_OUTPUT --format 4
```

Both tools exclusively create the output; migration validates a clean source,
retains it byte-for-byte and preserves node IDs, data, owners and modes. V4
cannot be downgraded. Pending recovery must first be completed on a disposable
copy before migration. The new provisioning marker is `MINIKN04`; existing
`MINIKNEW` behavior is unchanged.

V4 retains v3's 512-byte header, 32 64-byte records, 32 16-byte attributes, and
32 fixed 2MiB extents. Holes and arbitrary acyclic parent indices are permitted;
unused records/attributes must be zero. Metadata ends at byte 3072; extents
end at byte 67111936 (sector 131078). Appended storage comprises one control
sector, six metadata undo sectors, and 4096 extent undo sectors, giving 135181
sectors total. Resident recovery buffers are bounded to 4KiB, not an image-sized
allocation. File data checksums remain in each record; metadata checksum and
generation remain in the header.

The [bounded block read cache](performance.md) also covers undo/recovery reads.
Every overlapping main/undo/control write invalidates its cached range before
DMA, and every storage/device error clears all entries. It does not cache writes
or replace any recovery validation or mandatory FLUSH.

## Undo and flush contract

Each v4 mutation saves the durable pre-operation metadata, plus the sector-aligned
changed data range (at most one 2MiB extent), to undo storage. Metadata-only
create/unlink/rename/chmod/chown save no extent. Write-at includes any zero-filled
gap; full replacement includes the overwritten range. Undo bytes are flushed
before publishing the control sector, which is then flushed before any main
header, metadata or file-data change.

The control sector has `MINIKUND` at bytes 0..8, extent index+1 at 8..12
(zero means no extent), extent offset at 12..16, length at 16..20,
FNV-1a checksum of saved metadata followed by saved extent bytes at 24..32,
and FNV-1a of control bytes 0..32 at 32..40. All other bytes are zero.
Offset/length are sector aligned and their sum cannot exceed 2MiB.

Main writes retain the original dirty-header/flush, metadata-write/flush,
clean-header/flush order. Data changes first flush the dirty header, and metadata
commit's dirty-header flush also orders prior data writes. After the clean
header is durable, undo control is cleared and flushed before success is
acknowledged. Errors unmount `/data`; ambiguous DMA remains quarantined by the
unchanged block driver. No persistence success is fabricated.

At mount, nonzero undo control requires writable media. Control bounds and both
checksums are validated before modifying the main image. Recovery restores the
extent and metadata, flushes them, restores and flushes the old header last, and
only then clears and flushes undo control. A second interruption repeats the same
bounded rollback. A zero control leaves the main image subject to full normal
validation. Invalid control/undo is rejected without repair; a read-only pending
transaction is rejected without writes. Before undo publication a cut leaves
the old main image; after publication a cut rolls back; during final control
clear either complete old or complete new state is permitted. Acknowledged
operations require the complete new state.

`tools/filesystem.py` exercises real 128MiB QEMU RAMFS/v4 namespace, descriptors,
cwd, DAC, repeated slot reuse and baseline resources, including a reboot.
`tools/filesystem-crash.py` (`make check-filesystem-crash`) builds separate
fault-checkpoint ISOs and SIGKILLs QEMU, without normal shutdown. It covers
94 v4 cuts across seven mutation types and five recovery phases, comparing the
entire main region to exact pre-operation and acknowledged snapshots. The
original v3 dirty-write cut is a negative control that must reject mounting.
Malformed control, bounds, undo metadata/data and read-only pending recovery
are rejected without touching the image. No host disk or default image is used.
Crash-checkpoint builds must use both a separate ISO and ISO_ROOT; the image
target rejects default outputs (including equivalent absolute/relative paths)
before building. Compiler failures print their flushed build log before
temporary cleanup and propagate the original error, without retries.

Disk-only native file utilities are documented in `user/FILETOOLS.md`.
`cp -r` and directory-capable `tar` use bounded 32-node/16-depth preflight,
without changing syscall numbers, RAMFS nodes or persistent capacities.
Archive-file extraction validates before mutation; stdin extraction is streaming.
Neither recursive copy nor multi-member extraction reserves nodes or provides
atomic rollback, and neither merges or overwrites existing destinations.
`tools/filetools.py` checks nested copies/archive roundtrips, malformed trees,
permissions, text differences and filters on disposable 128MiB guests, including
read-only/reboot checks and the original exact-capacity/resource tests.
