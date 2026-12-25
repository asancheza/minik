# Native packages and the signed HTTPS repository

Minik packages are optional static x86_64 Minik ABI 1 ELF programs, not Linux
binaries or shell installation scripts. The built-in `pkg` is the only additional
RAMFS executable. Optional apps are not embedded into the kernel.

```
pkg update
pkg search
pkg search calc
pkg install calc
pkg upgrade calc
pkg upgrade
pkg remove calc
pkg list
pkg verify
pkg verify calc
pkg doctor
pkg clean
pkg run calc 6 * 7
pkg recover
```

Mutations require uid 0 and writable, explicitly provisioned storage. Legacy
dependency-free installation and update still support MinikFSv3. Upgrade, removal,
recovery, cleanup and dependency transactions require **MinikFSv4**; older disks
receive an explicit error, never automatic migration or formatting. `search`, `list`, and
`run` use local metadata after update.
The normal shell does not search `/data/apps`: use `pkg run NAME [ARGS]` or the
absolute `/data/apps/NAME` path. `pkg run` checks the receipt, size, digest, ELF,
and executable permissions again before spawning. Child applications receive only
the three standard descriptors, not the package-manager lock.
Decoded argv preserves quoted strings and empty arguments through `pkg run`;
the original raw suffix is separately retained for existing GET_ARGS applications.

The original eleven 0.1.0 packages are `edit`, `calc`, `less`, `sysmon`, `httpd`,
`json`, `notes`, `mdview`, `2048`, `tetris`, and `sudoku`. All are original
MIT-licensed applications; the repository also distributes the applicable
third-party notices. See [application controls and limitations](../apps/README.md).
Their payloads are 34,040-46,520 bytes after stripping separate distribution copies;
debug originals remain in the build output.

The expanded sixteen-entry signed catalog also includes genuine sbase `c-wc`
and `c-sort`, upstream `jq 1.8.2` with Oniguruma/decNumber, BSD kilo (package 0.0.2) and
reduced ASCII GNU nano 9.4 (package version 9.4.1). The original eleven payloads
remain byte-identical. jq is 704,384 bytes and requires writable MinikFSv4;
the existing 1 MiB aggregate TLS wire bound still applies. These are native
static ports, not Linux binaries or a full POSIX/libc environment. See
[corresponding source and licenses](pkg/NATIVE-SOURCES.txt) and the
[native-port guide](guide.html#native-ports).
Browse the [app catalog and real guest captures](apps.html).
The editor patch releases accept real terminal dimensions beyond 120x48 through
dynamic screen storage, within the unchanged memory budgets. Live terminal
resize detection is not implemented; restart the editor after resizing.

## Trust and bounds

Production downloads use
`https://alejandrosanchezacosta.com/minik/pkg/`. TLS uses the existing maintained
MbedTLS and Mozilla certificate bundle, including certificate/hostname/time
verification. Catalog signatures are detached ASN.1 DER P-256 ECDSA signatures
over SHA-256 of the **exact** `catalog.json` bytes, verified by MbedTLS against
the public key compiled from `packages/pkg/trust/publisher.der`. Downloaded
`publisher.der` is informational, never a new trust source. There is no unsigned
fallback, user-supplied repository/key override, insecure switch, or install hook.
Rotating the production signing key requires an explicitly reviewed Minik rebuild.
The published catalog expires after 30 days: maintainers must re-sign and deploy
fresh metadata before expiry. `pkg update` refreshes that metadata; it does not
upgrade installed executables. Published versioned payloads must stay immutable.

The legacy strict JSON catalog remains accepted unchanged:

```
{"format":1,"arch":"x86_64","abi":1,"serial":7,"expires":1893456000,"packages":[{"name":"calc","version":"1.0.0","path":"calc-1.0.0.elf","size":12345,"sha256":"<64 lowercase hex characters>"}]}
```

The example digest is a placeholder, not a valid catalog. Unknown/duplicate keys,
duplicate names, wrong architecture/ABI, escaped metadata strings, malformed JSON,
traversal, invalid names/versions, expired catalogs and serial rollback relative
to the readable cached catalog are errors. Names are 1..24 lowercase ASCII
letters/digits/hyphens, starting with a letter/digit. Versions have exactly three
decimal components of 1..6 digits, without leading zeroes except `0`.
Artifact paths must equal `NAME-VERSION.elf`. Catalogs are at most 16 KiB, 1536
JSON tokens, depth 6, strings 96 bytes, and 16 packages. Catalog validity is at
most 90 days ahead of the guest UTC clock. Keep that clock correct. Signatures
are 8..72 bytes; each artifact is 64..1048576 bytes. Buffered HTTP retains its
256 KiB body bound. V4 artifacts stream through 4 KiB blocks to the private
`.stage` file, with incremental SHA-256 and independent disk readback through
a fixed 64 KiB verification workspace. Header bounds, receive-call/time budgets,
five-redirect limit and HTTPS downgrade rejection remain. The streamed body
bound is 1 MiB and the HTTP wire budget is 1.5 MiB; TLS retains its existing
1 MiB aggregate send/receive wire budget, so a full 1 MiB HTTPS body cannot fit
after request, handshake and record overhead. The catalog/body limit is not a
guarantee that every accepted size can be transported within the TLS budget.
The current measured jq ELF is 704384 bytes after the libc numeric update;
its actual HTTPS installation and the
exact-1-MiB TLS rejection/failed-stage cleanup passed on a serialized single-CPU
128 MiB native guest using disposable test trust, with unchanged frame baseline.
The readiness-gated `tools/pkg-jq-native.py` harness records digest-bound results;
CPUs 2/4 have not been run for this port.
Non-200 responses never reach the file sink. Signed expected length and digest
must match exactly, and ELF headers/load-page checks run before publication.
Failed downloads remove their unpublished stage or report cleanup failure.
V3 preserves pre-write in-memory verification up to 256 KiB; larger artifacts
require v4 rather than writing unverified bytes to a live legacy executable.
Health, run, recovery and cleanup use the same artifact bound without allocating
a whole-artifact buffer. Kernel frame quotas and disk-file capacity are unchanged.

### Authenticated, bounded dependencies

Catalog `format:2` retains the same top-level keys and requires one additional
key on **every** package: `"depends":[]` or, for example,
`"depends":[{"name":"base","version":"1.0.0"}]`. These bytes are covered by the
same pinned signature as everything else; there are no unsigned sidefiles.
Format 1 must not contain `depends`, and means no dependencies. Unknown keys,
duplicate dependency names and more than four direct requirements are errors.

There is exactly one offered version per name. Constraints are **exact versions**,
not ranges, alternatives, virtual packages or a general distribution solver.
Resolution follows signed catalog/root order and dependency-array order in
deterministic depth-first postorder, deduplicating shared dependencies. At most
16 vertices and 64 edges are traversed; recursion depth is at most 16. Unknown
names, version conflicts, cycles and fixed-bound exhaustion fail explicitly
before the first package mutation. A projected final receipt set is checked
against all installed reverse requirements before downloads begin.

`install NAME` installs missing dependencies first; it does not implicitly
upgrade conflicting installed versions. `upgrade [NAME]` permits only numeric
three-component version increases (not lexical comparison); without a name it
selects all installed packages. A missing catalog entry, downgrade, conflicting
pending legacy version or changed metadata under the same version is an error.
Exact installed versions are reverified and skipped. No garbage collection or
automatic dependency removal occurs. `remove NAME` refuses a still-required
package. These checks use the **installed version's persisted requirements**,
not the latest catalog: updating A1's catalog entry to A2 cannot discard A1's
requirement on B or invent an A1 requirement on C.

ELFs must be static ET_EXEC ELF64 little-endian x86_64, at most 16 program
headers, no interpreter/dynamic segments, no write+execute segments or overlapping
load pages, addresses in `0x400000..0x1000000`, and an entry in executable
file-backed bytes. A conservative 480 load-page budget leaves room within the
kernel's 512-owned-frame process limit for the initial stack and page tables.
The kernel independently validates the ELF during normal streamed spawn.
Actual group quotas may be lower; allocation and spawn errors are reported.

## Persistent layout and interrupted operations

The steady layout uses one directory, three shared files, and one executable per app:

```
/data/apps/
    .lock
    .catalog
    .state
    calc
```

Including the filesystem root, 16 packages use 21 of the 32 persistent nodes.
Transactions additionally use bounded `.stage`, `.txn-new`, `.txn` and
`.state-new` files; atomic v4 catalog refresh uses `.catalog-new`. Reserve spare
nodes for these, not just for the final executable.
Other files, including notes, consume the remaining nodes normally. There are no
per-app directories/receipts. Full, missing, read-only, incompatible, corrupt,
permission-denied or I/O-failing disks produce explicit errors.

Pkg checks root ownership and absence of group/world write access on `/data`,
`/data/apps`, and its files. Metadata must be regular and non-executable. It uses
one cooperative nonblocking advisory `FD_LOCK` on `.lock` for all mutations,
search, list, health diagnostics, and run's verification/spawn. A competing
operation fails with `WOULD_BLOCK`; it does not steal stale PID locks. The kernel owns locks through
shared open-file descriptions; final close, exit or fault releases them. This is
an advisory lock, not protection against arbitrary noncooperating uid-0 programs.

The catalog cache is a single file containing `MINIK-PKG-CATALOG-1\n`, a one-byte
signature length, signature, then the exact JSON. Signatures are reverified
when loading it. The legacy `.state` is an at-most-8192-byte append-only journal beginning
`MINIK-PKG-STATE-1\n`. Each package has a `P NAME VERSION SIZE SHA256\n`
reservation and, only after completion, a matching `I ...\n` receipt. Conflicting,
duplicate, truncated or malformed records cause an explicit error. Pending
reservations are never reported as installed. It remains readable on v3 and v4.

Legacy v3 installation downloads into bounded process-owned memory, verifies size/digest
and ELF before touching the payload, reserves a free name, writes with mode
`0600`, closes, reads back and verifies, changes mode to `0555`, then appends the
installed receipt. It refuses to overwrite a file without a matching pending
reservation. Repeating installation of the same installed version verifies it;
repeating a matching pending reservation retries its payload safely. V4 transactions
also accept matching legacy pending reservations; they never infer installation
from an unverified partial file.

On v3 there is **no rename/unlink transaction, crash journal, atomic catalog
replacement or power-loss durability guarantee**. Interruption during legacy
catalog/state writes can require explicit offline inspection/recovery using a
backup; pkg never silently resets metadata.

### V4 receipt snapshots and roll-forward intent

V4 replaces `.state` with an at-most-8192-byte snapshot:

```
MINIK-PKG-STATE-2
R calc 1.0.0 12345 <64 lowercase hex characters> base@1.0.0,other@2.0.0
```

`R` means installed, `P` means a retained legacy pending reservation; `-` means no
requirements. There is exactly one record per name. The snapshot is local
root-owned, non-executable metadata, not a new remote trust source; requirements
come only from verified signed catalog bytes at installation. Both v1 and v2
parsers reject malformed, duplicate or truncated records.

Under the existing advisory lock, each v4 package change has these real phases:

1. Download into bounded memory and verify size, SHA-256 and ELF. Write private
   `.stage`, close, read back and verify, then set `0555`. Never truncate the
   live installed executable. Removal instead verifies the old installed file.
2. Write/read back `.txn-new` and atomically rename it to `.txn`. Its exact
   format is `MINIK-PKG-TXN-1\nNAME\nBEFORE\nAFTER`, where BEFORE and AFTER are
   complete newline-terminated state files separated by one extra newline.
   The maximum is 16512 bytes. Parsing validates that only NAME changes, its
   new receipt is installed (or removed), and all other records are identical.
3. Activate with `.stage` to live-name atomic rename, or unlink for removal.
4. Verify the activated executable again, or confirm removal; write/read back
   `.state-new`, set `0644`, and atomically replace `.state`.
5. Read back committed state, remove residual staging files, then unlink `.txn`.
   Only after this does the command report the package installed/removed.

The journal and stage are `0600` while written; metadata remains non-executable.
Before journal publication, the old namespace/state remains authoritative:
`pkg recover` discards private pre-intent staging. After publication, `list`,
`run`, `search` and `update` fail explicitly while an intent exists. Root can
run **`pkg recover` offline**, or resume install/upgrade/remove, which recovers
first. Recovery accepts only the recorded before/after state, verifies staged
or activated payload bytes and permissions, refuses unexpected live files and
state mismatch, and repeats activation/state publication/cleanup idempotently.
Truncated or inconsistent intents fail closed for offline inspection, not a
fabricated receipt. A cleanup error is an error even if the state commit
already happened; recovery determines the actual phase, not the command's exit.

This is **not an atomic graph transaction**. A later dependency download or
write may fail after earlier packages were committed. Their receipts remain
honest; retry `pkg upgrade NAME` (or `pkg upgrade`) with compatible signed
metadata. During an interrupted multi-package version transition, old dependents
can temporarily have unsatisfied exact requirements. `list`/`run` refuse such
inconsistent installed requirements rather than claim the whole graph is usable.
Individual file/namespace operations rely on MinikFSv4's recovery protocol;
package-level intent does not add a stronger disk/host power-loss guarantee.
No arbitrary hooks are supported. Cached serial rollback protection is not a
hardware monotonic counter and does not survive reverting the disk. Parent
directories and unrelated files are never removed or reformatted by pkg.

### Offline health and cleanup

`verify [NAME]` checks installed receipt size, SHA-256, ELF, ownership and exact
`0555` permissions using the same verifier as `run`. `doctor` checks all receipts
and explains each installed version's recorded exact requirements, including
missing or conflicting versions and pending reservations. Both take the existing
lock without creating files or changing disk contents and work without network,
including on read-only storage and as nonroot when paths are readable. Neither
loads the latest catalog or treats it as evidence for an older installed version.
Missing state is explicitly unknown, malformed state and pending transactions
fail closed, and failed verification, pending receipts or inconsistent installed
requirements produce a nonzero exit. Payload failures are reported per package
so a damaged app does not hide the other payload results. Selecting one package
still checks the complete installed dependency graph.

There is no retained download cache: only the signed catalog is cached.
`doctor` identifies the four known temporary files. `clean` requires uid 0,
writable MinikFSv4 and the existing mutation lock. It refuses a published `.txn`,
pending legacy reservations, missing/invalid state, inconsistent dependencies or
damaged installed payloads; it does not perform recovery or repair corruption.
After preflighting every temporary file's type, ownership, permissions and size,
it removes only `.stage`, `.txn-new`, `.state-new` and `.catalog-new` left before
intent publication (or after completion). Partial unpublished temporary contents
may be discarded; active recovery inputs never are. It reports removed files and
bytes, including an explicit zero when there is nothing to clean. It preserves
`.lock`, `.catalog`, `.state`, every installed/referenced payload and all unknown
paths.

## Offline publisher workflow

The private production signing key belongs **outside Git and public outputs**:

```
python3 tools/pkg-repository.py init ~/.config/minik/pkg-publisher
```

This command requires a nonexistent destination and creates a mode-0700 directory,
mode-0600 `publisher.pem`, and PUBLIC `publisher.der`. Copy only the DER public
key into `packages/pkg/trust/publisher.der`, review its fingerprint and rebuild.
Never print, attach, publish, or commit `publisher.pem`. Back it up securely.
Initialization will not overwrite an existing publisher.

Prepare a JSON array manifest with `name`, `version`, `elf`, and `license` for
each package. Optionally add `depends` with the exact format above; doing so on
any entry emits format 2, including empty arrays on other entries. The publisher
rejects invalid/unknown/conflicting/cyclic dependency graphs before creating
output. Without `depends`, it still emits the unchanged format 1 schema.
Paths are relative to the manifest. Example:

```
[{"name":"calc","version":"1.0.0","elf":"../target/x86_64-unknown-none/release/calc","license":"../LICENSE"}]
```

Use the original debug ELFs as inputs. On a host with OpenSSL and GNU cross
binutils (the existing Minik Docker image has both):

```
python3 tools/pkg-repository.py build \
  --key /private/publisher.pem \
  --public-key packages/pkg/trust/publisher.der \
  --manifest /staging/packages.json \
  --output /staging/release-new --serial 42 --days 30
```

Repeat `--notice PATH` to preserve shared third-party notices under `notices/`,
including `user/tls/NOTICE`, the MbedTLS license, and Mozilla roots license when
distributing HTTP-linked programs. Select the app's actual owner-approved license;
the example does not assign a license to Minik.

The key must match the pinned public key. Output must be a **new** directory,
separate from private publisher storage. All ELF/license/manifest inputs are
prechecked to exclude the publisher directory and signing-key aliases before
copying anything. The tool strips separate copies, preserves original ELFs and
licenses, validates bounds/ELFs, hashes artifacts, signs exact catalog bytes and
verifies its own output signature. Failed output is explicitly marked unsuccessful
on stderr; never publish it. Signing is offline and does not upload anything.
Publish only the resulting public directory over HTTPS, ideally staging all
artifacts before switching the catalog/signature pair. A transient mismatched
pair fails closed. Keep prior immutable versioned artifact URLs available.

Tests create separate temporary publisher keys, TLS fixtures, target directories,
ISOs, and disposable disks. Test key/URL build inputs require
`MINIK_PKG_TESTING=1` plus TLS test trust and must never target the production ISO.
The production key is not used by tests.

`python3 tools/packages.py` runs the real HTTPS fixture and disposable v3-disk
suite, including invalid trust/catalog/payloads, contention, interrupted pending
retry, reboot, capacity/permissions/quota, read-only/missing/corrupt disks and
injected block I/O failures. With the optional app originals already built, use
`python3 tools/packages.py --apps-dir target/x86_64-unknown-none/release --installed-image build/all11-pkg-test.img`.
The image destination must not exist; it receives a stopped disposable image with
all eleven apps genuinely installed via signed HTTPS. It is a test artifact, not
a production disk or public release. The app suite can consume a copy with
`python3 tools/optional-apps.py --pkg-image build/all11-pkg-test.img`.

`python3 tools/pkg-lifecycle.py` uses separate generated TESTONLY signing/TLS
keys, a private HTTPS fixture and disposable v4 disks in 128 MiB guests. It
exercises signed dependency installation, installed reverse requirements,
upgrade/removal, resource failures and hard QEMU termination/reboot at each
real stage/intent/activation/state/cleanup boundary. Test-only `/tmp/pkg-cut`
phase pauses are compiled out of production behavior and require the existing
explicit test-trust build. No production key, disk, guest or release is used.
