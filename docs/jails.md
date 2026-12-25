# Bounded native jails

These are an educational Minik facility, not Linux containers, FreeBSD jails,
or a production security boundary. No existing syscall numbers, records,
signed-application ABI 1, executable staging or fixed table limits change.
There is no extra embedded executable.

## API and terminal command

| ID | Arguments | Result |
| --- | --- | --- |
| 160 `JAIL_ENTER` | root path pointer, path bytes, UID, GID | 0: irreversible entry |
| 161 `JAIL_INFO` | record pointer, 0, 0, 0 | 0: `JailInfo { handle: u64, network: u64 }` |

IDs 162-191 stay reserved. `user::jail_enter` and `user::jail_info` are typed
wrappers. Handle 0 means unjailed; a jail's handle is its entering process's
monotonic PID and is inherited by descendants. It is not a reusable table
slot or an authority to join a jail. `network` is 0 in a jail and 1 outside
(policy availability, not hardware/link availability).

Entry requires an unjailed UID-0 caller, an existing directory, and nonzero
32-bit UID and GID. Init, processes with unreaped children, and processes with
other unjoined tasks cannot enter (`BUSY`). Bad IDs/pointers/path encodings
return `INVALID`; missing paths and file roots return the existing filesystem
errors. Permission/descriptor-capacity failures leave the process unchanged.
No exit, nested entry, attach-other-process or quota-management privilege is
provided. The original `SET_IDENTITY` cannot recover root or change credentials
after entry.

```text
minik> control jail-info
jail=0 network=1
minik> control jail /bin 1001 77 0 /echo hello from a bounded jail
hello from a bounded jail
```

`control jail ROOT UID GID GROUP COMMAND` attaches the command runner to an
existing group when GROUP is nonzero, enters, spawns COMMAND, and waits,
propagating its status. GROUP 0 keeps inherited membership. Configure quotas
outside the jail using the existing `control create/limit` commands; there
are no new quota defaults and unlimited membership remains unlimited.
Empty groups can be removed by the outside supervisor after reaping.
`control jail-info` also works inside a jail; `control id` includes group
metadata and is deliberately denied there.

## Exact protections

Absolute names start at the retained root directory node. Relative names
start at retained cwd; `.` stays put and `..` stops at the jail root, including
absolute paths containing dot components. `getcwd` returns `/` at that root
and otherwise only the relative suffix. This resolver covers directory/file
reads, stat, chmod/chown, create, open, write, unlink, both rename operands,
chdir, capacity queries, and executable loading. Removing or renaming the
jail root from inside returns `BUSY`.

Original SPAWN bare executable names still search `/bin/NAME`, now **inside** the root.
The shell's additive argv launch searches its bounded exported PATH instead,
with every candidate passed to this same kernel resolver inside the jail.
PATH never grants access to an outside executable. Environment/argv snapshots
are inherited without changing jail identity, root, descriptors or quotas.
Explicit executable names use the same resolver. A root of `/bin`, as in the
example, exposes `echo` as `/echo`, not `/bin/echo`. For a useful shell root,
install its programs in ROOT/bin on a private persistent image and launch
`/bin/sh`. Host binaries are not implicitly made available.

Entry closes **all** previous file/pipe descriptions, including redirected
stdin/stdout/stderr and extra descriptors, releases all caller-owned sockets,
and installs fresh console descriptors 0-2. It changes root, cwd, identity and
membership together after fallible preparation. Spawn and spawn-with-stdio
inherit only subsequent in-jail descriptions, root/cwd, identity, jail handle,
and the existing hierarchical frame/task/CPU group. Threads share these
process-owned restrictions. Normal exit, kill and orphan retirement release
the retained directory nodes and existing descriptor/socket/quota resources.
No jail object needs separate deletion.

Both process enumerators show only the caller's jail handle, even when another
jail has the same UID. Outside parents (including reparented init) appear as
PID 0. PIDs are not renumbered. Kill cannot target an outside process or
another jail; normal same-UID kill within the jail remains available.
Outside supervisors retain their existing process visibility and kill rights.

The network policy is deliberately **no network**, not a virtual network:
socket creation, every socket operation, ICMP ping, network configuration,
address/ARP/DHCP metadata and socket diagnostics return `PERMISSION`.
Global allocator/process counts, CPU counter records, storage metadata and
group metadata are also denied instead of returning misleading fake values.
Jailed processes cannot claim console-controller authority, halt the machine,
flush global storage, change ownership or administer/escape quota groups.
Their own runtime process records, clock, entropy, task/current-CPU IDs and
ordinary permitted filesystem/descriptor/thread calls remain available.
All unjailed behavior is unchanged.

A process which held the console controller before entry also loses its old
cooked mode and buffered input when entry installs fresh console descriptors.
An outside controller's existing lease still governs ordinary jailed children.

## Important limitations

There are no mount, PID, user or network namespaces, virtual devices, private
console, supplementary groups, saved credentials, syscall filter, per-jail
disk quotas or automatic resource limits. The global fixed tables and kernel
are shared. Console reads still follow the existing outside controller's
input policy; output is shared. Timings, physical node identifiers and current
CPU IDs are not hidden. Existing DAC still applies, including search permission
on backing ancestors outside the chosen root; choose accessible backing paths.
The existing global path-length limit includes the backing root prefix.

Persistent-root jails retain the existing reentrant storage namespace lease
across root/cwd reconstruction and path operations. A nonzero RAM root cannot
move cross-backend or reach the global `/data` mount, so its paths and getcwd
take no disk lease: RAM operations and executable loading continue during
unrelated held disk I/O. A global `/` root uses the existing mount-aware
namespace selection, including traversal through `/data`; getcwd acquires a
lease only when the retained cwd or root is persistent.

A trusted outside administrator can move
or modify backing nodes and quota membership. If it moves cwd outside the
root, relative resolution and getcwd fail with `PERMISSION`; an absolute
in-jail chdir can recover. Previously opened in-jail files retain their normal
open-node lifetime even if a trusted administrator later moves them.

Entry does not erase caller memory, executable code or already-read secrets.
The caller and outside supervisor are trusted during setup. Do not load
untrusted code as root and expect later entry to undo its prior actions.
For untrusted work, prepare a trusted runner first, enter, then spawn the
program. Sharing an overlapping backing tree between jails permits ordinary
DAC-authorized file communication; there are no copies or overlays.

## Actual guest checks

Inside the native ARM build image, without attaching an existing user disk:

```sh
make image
python3 tools/jails.py --cpus 1 2 4
python3 tools/io-disk-progress.py --cpus 1 2 4
python3 tools/filesystem.py
python3 tools/groups.py
python3 tools/runtime.py --cpus 1 2 4
```

The jail driver uses 128 MiB guests with no disk or private named disposable
v4 images. Existing `probe` contains the tests: invalid entry and
child/thread rollback, absolute/relative escapes and destinations, cwd,
outside FD/pipe/stdin/stdout and socket removal, immutable identity,
descendant inheritance, same-UID peer visibility/kill denial, external
supervisor retirement, task quota inheritance, repeated cleanup and exact
physical-frame restoration. The v4 images are validated after shutdown.
The I/O driver suspends actual `pwritev` requests and requires RAM-rooted
jail open/read/stat/rename/unlink/chdir/getcwd and relative spawn to finish
before releasing the request, under the unchanged 1.5-second independent
progress deadline. It also checks RAM paths under a global-root jail and
retains the original ordered-write, flush, timeout and late-DMA checks.
