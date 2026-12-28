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

Additive syscall 272, `RENAME_NO_REPLACE(old_ptr, old_len, new_ptr, new_len)`,
is exposed as typed Rust `rename_no_replace(old, new) -> Result<()>`.
It preserves the existing path bounds, DAC/jail/mount rules and normal
145 `RENAME` replacement behavior. An existing destination, including the
same source name, returns `EXISTS` (-7) without detaching either node or
changing their data, identity or permissions. Destination checking and the
successful move share the same MinikFS lease and metadata transaction
(v4 whole-image journal or v5 bounded redo);
there is no application-level stat/rename race. RAMFS uses its existing
kernel-gate namespace serialization. On supported filesystems, missing
sources and other errors propagate unchanged; readonly v4/v5 returns `READ_ONLY`,
and v2/v3 return `FS_VERSION`. No copy fallback,
quota, stack, process-wide lease or original-image changes are introduced.
Trash metadata/recovery/UI are separate consumers of this primitive.
`tools/filesystem.py` covers collisions, file/directory move and restore,
open identities, two barrier-synchronized contenders, DAC/jail errors,
readonly/unsupported disks and exact retirement. A private baseline ISO
can be passed to `tools/filesystem-crash.py --iso <private.iso>
--operation rename-no-replace` to restrict mutation cuts to this operation
while retaining exact rollback, interrupted metadata recovery and negative
controls. Both runners honor `CPUS=2|4` without changing memory budgets.
`tools/filesystem-v5.py` also runs the collision, identity, directory and
two-contender no-replace cases on private 2/4-CPU v5 guests.
`tools/office-native.py --format 5 --extended` exercises real Office saves,
reboot persistence and readonly errors on v5; its default remains v4.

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

## Explicit v5 allocated blocks

V5 is a separate opt-in backend; normal provisioning still defaults to v3.
Mounting v1/v2/v3/v4 retains the original implementations, limits and recovery
behavior. No mounted image is converted or formatted automatically. V5
provisioning writes a complete new, sparse, clean volume exclusively; it is not
a marker which could cause an existing volume to be reformatted.

```
python3 tools/disk-image.py --format 5 --size-mib 64 --nodes 128 NEW_IMAGE
python3 tools/upgrade-image.py STOPPED_SOURCE NEW_IMAGE --format 5 --source-stopped
python3 tools/upgrade-image.py STOPPED_SOURCE NEW_IMAGE --format 5 --source-stopped \
    --size-mib 128 --nodes 256 --add /data/program=HOST_FILE
```

The copy tool accepts clean v1/v2/v3/v4 sources, retains the source byte-for-byte,
preserves existing inode indices, owners and modes (v1 gets root:root and
755/644), and streams installed file contents. A source must be a **stopped
regular disk-image file**, not a live VM disk, device or symlink. A shared
advisory source lock and before/after stat checks reject conflicting writers;
they do not replace stopping the guest. Dirty, corrupt, unsupported, pending
recovery and unexpectedly oversized legacy inputs are rejected before creating
the output. Recover a private copy with its original kernel first if necessary.
V5-to-legacy downgrade is not supported. Failed copies remove only their own
new incomplete output. Existing output paths, including dangling symlinks, are
never overwritten.

The deliberate inode quota is 64..65536, chosen at provisioning, with 128 by
default. Every inode consumes one disk sector, not a resident table entry or
a permanently reserved 2MiB file slot. The bounded on-disk allocation bitmap
tracks 4KiB physical blocks; each block has a checksummed header and seven
512-byte payload sectors (3584 bytes). A linked chain of these single-block
extents belongs to one inode, with checked owner, ordinal and next pointer.
Files allocate blocks as they grow, and shrink/delete returns them to the
bitmap. All seven payload sectors of newly allocated blocks are initialized,
including the unused tail. Truncation clears retained tail bytes; regrowth
never exposes prior contents. There are no sparse holes: seeking beyond EOF
and then writing durably fills the intervening gap with zeros.

A 64MiB, 128-inode volume has 16365 data blocks and a theoretical single-file
capacity of 58,652,160 bytes, shared with all other files. Actual writes can
exhaust free blocks sooner. The maximum validated block quota is 1,048,576
(about 4GiB physical data); disk sectors fit the existing u32 superblock field.
Metadata is scanned on disk with fixed-size buffers. A single bounded extent
cursor accelerates sequential I/O; random seeks and shrinking long chains may
require linear scans, and repeated tail removal can be quadratic. No dynamic
kernel allocator, large resident inode array, new syscall, timestamp, hardlink,
symlink, or invented stat field is required. Existing recursive file utilities
may retain their deliberate 32-node preflight quotas independently of the
filesystem's larger quota.

V5 keeps the existing storage lease, OFD reentrant leases/shared offsets, task
FIFO ordering, DAC, canonical path and cwd rules. An unlinked/replaced open file
becomes a disk-resident orphan, still readable/writable through its original
description. Its index and blocks cannot be reused while referenced. Once the
last reference closes, the next allocation/resize or namespace mutation reclaims
eligible orphans in bounded transactions. After a crash, orphan allocations are
validated and remain owned until such reclamation; clean read-only mounts do
not change the disk. Directory deletion is immediate and preserves
`NOT_EMPTY`-before-`BUSY` behavior.

### V5 sector layout and redo contract

All integers are little-endian. Sector 0 is `MINIKFS\0`, version 5, sector
size 512, total sectors, inode quota, payload capacity 3584, and clean flag 1
at the original u32 offsets 8..28. Generation is u64 at 32; bitmap and data
starts are u64 at 40 and 48; block count is u32 at 56. Reserved bytes are zero.
An FNV-1a checksum of bytes 0..504 is stored at 504 in superblocks, used inode
records, extent headers and journal controls (corruption detection, not
authentication).

Sector 1 is the journal control, and 2..17 hold up to sixteen redo sectors.
Inodes begin at sector 18. Their fields are kind/name length/orphan flag at
0/1/2, parent u32 at 4, size u64 at 8, head/tail block IDs u32 at 16/20,
uid/gid/mode u32 at 24/28/32, and up to 47 UTF-8 name bytes at 40.
Unused records must be entirely zero. The bitmap follows the inode quota;
data starts at the next 8-sector boundary. Block IDs are one-based; zero means
no block. Extent headers contain `MINIKB05`, next/owner/ordinal u32 at 8/12/16,
and FNV-1a of the complete seven-sector payload at 24.

Each transaction stages at most sixteen sectors in a fixed 8KiB buffer,
including its superblock generation change, data, extent links, bitmap changes
and inode update. It writes and FLUSHes journal data before publishing and
FLUSHing `MINIKR05` control. Control holds count u32 at 8 and up to sixteen
target-sector/payload-checksum u64 pairs at 16. Only then are main sectors
written and FLUSHed; control is cleared and FLUSHed before acknowledging
success. Every driver error invalidates the read cache and unmounts `/data`.
The original FLUSH feature requirement, configuration failure handling and
2000ms permanent ambiguous DMA failure/quarantine are unchanged.

Recovery validates control, unique metadata/data targets (never the journal
or alignment padding),
every redo checksum, the immutable superblock layout and the generation
transition **before writing**. A bounded read-through view of the staged sectors
then validates the complete candidate inode/extent/allocation graph without
changing the main disk. Invalid redo metadata or allocation accounting is
therefore rejected even when its sector checksums are correct.
Recovery replays the committed sectors, FLUSHes,
clears control and FLUSHes again. A second interruption repeats this replay.
Without published control, staged journal bytes are ignored and main state
remains old. With durable control, recovery finishes the new transaction.
Malformed/torn controls or payloads and read-only pending recovery are rejected
without writes. Sector checksums detect torn writes; no claim of atomicity for
arbitrary torn sectors or malicious checksum-forging hardware is made.
Mount also streams and validates all used inodes and extent payloads:
bounded paths/offsets/lengths, parent chains, sibling uniqueness, owner/ordinal
chains, cycles, overlaps, tail initialization, bitmap padding and allocation
accounting. Leaked or missing allocations are rejected, not silently repaired.

**Atomicity is per bounded transaction, not per large syscall or whole file.**
Metadata create/rename/chmod/chown commits in one transaction. Writes can
commit multiple block-sized portions; zero-gap growth, multi-block shrink,
orphan reclamation and replacement can also commit multiple portions.
Successful calls require every portion to have completed real FLUSH.
Disk-full writes return a durable short count when some requested bytes were
written, or `DISK_FULL` otherwise; writes at the capacity boundary retain
short-write behavior. Backend errors return the real error and unmount rather
than report successful persistence. An error/power cut can leave an already
committed prefix, an intermediate file size, or a committed namespace change
with pending orphan reclamation. Full replacement first truncates, so it is
**not** v4's whole-file rollback contract; this is explicit v5 opt-in, not a
silent downgrade of an existing volume.

`tools/test-minikfs5.py` covers exclusive provisioning/copy, quotas, >2MiB host
installation, dirty/unsupported inputs and corrupt metadata/extent graphs.
`tools/filesystem-v5.py --iso PRIVATE_ISO` exercises actual original ABI programs
on a 128MiB guest: >32 linked nodes, exact >2MiB contents, zero-growth,
1/2/4-CPU read-only reboots, shrink/delete/physical block reuse, streaming
resource baselines, namespace/OFD/cwd/DAC, actual disk-full/short-write bounds,
bitmap-alignment boundary packing, and v4 copy compatibility.
`--crash` compiles private checkpoint ISOs and performs actual QEMU SIGKILL
cuts at staging, allocation/metadata application, durable commit, clear and
replay boundaries. Its eight single-transaction operations include first/append
allocation, overwrite, create/rename/chmod, shrink and free. Each of fifty
cuts compares a streamed SHA-256 of the entire main region (excluding journal
sectors) against the exact old or acknowledged new snapshot; replay cuts must
also match that new snapshot. Eight no-write controls include checksum-valid
invalid redo inodes, extents and allocation graphs, not just damaged checksums.
Private ISO/ISO_ROOT, target/embedded/MicroPython outputs
and temporary image fixtures must remain in the owning isolated worktree.
The v5 crash driver selects its own Cargo target directory, independently of
the caller's target setting, matching its private Make output paths.
The original v4 crash matrix also accepts `--iso PRIVATE_ISO`, which isolates
its target, embedded and MicroPython outputs and restores that private baseline
instead of writing the normal ISO.
`MINIK_TEST_ISO=PRIVATE_ISO python3 tools/io-disk-progress.py --format 5`
also suspends actual virtio writes and FLUSH with blkdebug on 1/2/4 CPUs,
checks ordered shared-OFD completion and independent RAM/jail progress, and
tests permanent 2000ms timeout, slot reuse and quarantined late DMA.
