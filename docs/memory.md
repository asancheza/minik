# Bounded demand memory

The original ABI, eager `ALLOC_PAGES` (11), 16 MiB heap cursor range, ELF loader,
64 KiB user stacks and original user allocator remain compatible. Anonymous
regions are additive native Minik operations, not Linux mmap, POSIX signals,
overcommit guarantees or a replacement libc allocator.

All calls use `int 0x80`, with arguments in RDI/RSI/RDX/R10. Existing records
and syscall layouts are unchanged. `user::memory` supplies wrappers.

| ID | Arguments | Result |
| --- | --- | --- |
| 235 `VM_RESERVE` | pages, protection, 0, 0 | positive page-aligned base |
| 236 `VM_UNMAP` | base, pages, 0, 0 | 0; remove the exact whole region |
| 237 `VM_PROTECT` | base, pages, protection, 0 | 0; change the exact whole region |
| 238 `VM_LIMIT` | maximum owned pages, 0, 0, 0 | 0; root outside a jail only |

239-244 remain reserved. Protection is exactly READ (1), READ|WRITE (3), or
READ|EXEC (5). W+X, unknown flags, no-access mappings, zero lengths, overflowing
lengths, unaligned/wrong bases and partial-region operations are rejected.
Existing W^X/NX and process-specific user-copy checks remain enforced.
Writable-to-executable transitions preserve contents, revoke write permission
and flush old translations before user return.

## Reservation, ownership and quotas

Each address space has at most 32 region descriptors. First-fit reservations
use only `[0x40000000, 0x50000000)`, separate from ELF, eager heap and guarded
stacks. Reserved pages in total cannot exceed the process's page ceiling.
Region descriptors are bounded process-slot storage; reserving untouched
pages allocates **no physical frames or page tables**.

The default process ceiling is 512 actual owned 4 KiB pages, not a structural
frame-array bound. Root outside a jail can explicitly change its own ceiling
to 1-8192 pages; lowering below current ownership or total reservations returns
`QUOTA`. New processes retain the safe default, rather than inheriting a raised
ceiling. An ancestor group's physical page limit can still reject allocation,
including in a process with a larger ceiling. Virtual reservations are not
charged as physical group pages and do not promise future capacity.

Ownership records are themselves dynamically allocated zeroed pages:
each contains a next pointer, count and 510 physical-frame entries. They grow
only as actual ownership grows, not with virtual reservation size. Metadata,
root/leaf page tables, eager images/stacks and demand data all consume the
same process ceiling and hierarchical group charges. Metadata frames count
in `RuntimeProcessInfo.owned_frames` and memory diagnostics. Empty record
pages and empty user page tables are reclaimed; shared kernel tables are not.
The global physical allocator's existing 512 MiB bitmap ceiling is unchanged.

## Faults, user copies and retirement

A genuine non-present user fault in a valid region allocates exactly the
missing zeroed data page and any necessary tables/ownership record. A second
fault waiting for the fair gate can observe a peer's completed mapping and
retry without allocating twice or killing the process. Non-region addresses,
permission/NX/reserved-bit faults and allocation failures use the existing
native fault termination path (page fault exit status 142), not fake signals.

Kernel user copies never dereference an unbacked user pointer. They first
validate the entire range/permissions, then resolve required pages and copy
through checked physical translations. A temporary software PTE bit marks
new pages during the synchronous gate-held copy transaction, avoiding a
buffer-sized stack allocation or a reservation bitmap. Failure removes only
those new pages and empty tables/records, preserving preexisting contents and
charges. A successful buffer preflight may allocate pages before an I/O wait;
those pages remain owned until unmap or normal process retirement.

Frame charges precede allocation. Table/metadata/data failures unwind partial
ownership and ancestor charges atomically. Mappings, unmap, protection changes
and destroy preserve the exclusive task/CPU lease and parked-NMI acknowledgement
contract. User CR3 is reloaded before returning; no stale user mapping survives
reclamation. Kernel/trap stacks, pinned future slots, DMA quarantine and
drain-before-destroy ordering remain unchanged. There is no kernel preemption,
SIMD expansion, general-purpose kernel byte heap, swap, file-backed mapping,
shared cross-process mapping, arbitrary brk or partial-region split/merge.
Callers must synchronize unmap/protection changes with their own threads.

## Native evidence

Build and test inside the cached ARM-native image, mounting **only this checkout**:

```sh
docker run --rm --pull=never --network none -e CARGO_BUILD_JOBS=2 \
  -v "$PWD:/work" minik-storage-dev make -j2 image \
  ISO=build/memory.iso ISO_ROOT=build/memory-iso \
  EMBEDDED_USER_DIR=target/x86_64-unknown-none/release/memory-embedded \
  MICROPYTHON_BUILD=/work/build/memory-micropython
docker run --rm --pull=never --network none \
  -e MINIK_TEST_ISO=/work/build/memory.iso \
  -v "$PWD:/work" minik-storage-dev python3 tools/memory.py
```

`probe memory` runs twice per private, diskless 128 MiB guest on 1/2/4 CPUs.
It reserves and touches 768 pages (3 MiB) under an explicit 2048-page ceiling,
verifies untouched zero charge, exact first/repeated access counts, resident
contents, the region-descriptor/aggregate reservation ceilings, concurrent shared-region first faults, kernel source/destination
copies, RO/NX/W^X and RX transitions, invalid ranges/overflow, process ceiling
failure, ancestor quota failure after partial copy allocation, ownership
metadata growth rollback, and exact unmap/thread/fault-exit frame recovery.
Transcripts are `build/memory-{1,2,4}.log`; the driver checks the external
free-page baseline after each complete probe.

Existing `tools/smp.py`, `tools/fpu.py`, `tools/groups.py`, `tools/runtime.py
--cpus 2`, `tools/smoke.py`, ABI tests and `tools/test-groups.py` cover original
SMP/TLB/lifetime, FPU, group, cancellation and ABI behavior. No live disks/VMs,
signing keys, network dependency fetches or increased guest memory are needed.
`make -j2 c-examples` and `tools/c-compat.py --cpus 2` additionally exercise
legacy native C startup/syscalls, disk ELF loading, persistence/read-only
permissions and exact recovery on disposable private v4 images.
Physical RAM exhaustion, real hardware, file-backed paging and arbitrary
application allocator adoption are not claimed by these proofs. Published
signed application payloads were not fetched or independently re-tested here.
