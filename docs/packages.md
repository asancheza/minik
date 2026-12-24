# Native packages and the signed HTTPS repository

Minik packages are optional static x86_64 Minik ABI 1 ELF programs, not Linux
binaries or shell installation scripts. The built-in `pkg` is the only additional
RAMFS executable. Optional apps are not embedded into the kernel.

```
pkg update
pkg search
pkg search calc
pkg install calc
pkg list
pkg run calc 6 * 7
```

`update` and `install` require uid 0 and a writable, explicitly provisioned
MinikFSv3 disk. `search`, `list`, and `run` use local metadata after update.
The normal shell does not search `/data/apps`: use `pkg run NAME [ARGS]` or the
absolute `/data/apps/NAME` path. `pkg run` checks the receipt, size, digest, ELF,
and executable permissions again before spawning. Child applications receive only
the three standard descriptors, not the package-manager lock.

The public 0.1.0 catalog contains `edit`, `calc`, `less`, `sysmon`, `httpd`,
`json`, `notes`, `mdview`, `2048`, `tetris`, and `sudoku`. All are original
MIT-licensed applications; the repository also distributes the applicable
third-party notices. See [application controls and limitations](../apps/README.md).
Payloads are 34,040–46,520 bytes after stripping separate distribution copies;
debug originals remain in the build output.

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

The strict JSON catalog has exactly these fields:

```
{"format":1,"arch":"x86_64","abi":1,"serial":7,"expires":1893456000,"packages":[{"name":"calc","version":"1.0.0","path":"calc-1.0.0.elf","size":12345,"sha256":"<64 lowercase hex characters>"}]}
```

The example digest is a placeholder, not a valid catalog. Unknown/duplicate keys,
duplicate names, wrong architecture/ABI, escaped metadata strings, malformed JSON,
traversal, invalid names/versions, expired catalogs and serial rollback relative
to the readable cached catalog are errors. Names are 1..24 lowercase ASCII
letters/digits/hyphens, starting with a letter/digit. Versions have exactly three
decimal components of 1..6 digits, without leading zeroes except `0`.
Artifact paths must equal `NAME-VERSION.elf`. Catalogs are at most 16 KiB, 512
JSON tokens, depth 4, strings 96 bytes, and 16 packages. Catalog validity is at
most 90 days ahead of the guest UTC clock. Keep that clock correct. Signatures
are 8..72 bytes; each artifact is 64..262144 bytes. Existing HTTP bounds remain
unchanged: 4 KiB headers, 256 KiB bodies, bounded receive calls/bytes and timeout,
at most five redirects, no HTTPS downgrade. Pkg additionally checks HTTP 200.
The signed expected payload length must match exactly.

ELFs must be static ET_EXEC ELF64 little-endian x86_64, at most 16 program
headers, no interpreter/dynamic segments, no write+execute segments or overlapping
load pages, addresses in `0x400000..0x1000000`, and an entry in executable
file-backed bytes. A conservative 480 load-page budget leaves room within the
kernel's 512-owned-frame process limit for the initial stack and page tables.
The kernel independently validates the ELF during normal streamed spawn.
Actual group quotas may be lower; allocation and spawn errors are reported.

## Persistent layout and interrupted operations

The layout uses one directory, three shared files, and one executable per app:

```
/data/apps/
    .lock
    .catalog
    .state
    calc
```

Including the filesystem root, 16 packages use 21 of the 32 persistent nodes.
Other files, including notes, consume the remaining nodes normally. There are no
per-app directories/receipts. Full, missing, read-only, incompatible, corrupt,
permission-denied or I/O-failing disks produce explicit errors.

Pkg checks root ownership and absence of group/world write access on `/data`,
`/data/apps`, and its files. Metadata must be regular and non-executable. It uses
one cooperative nonblocking advisory `FD_LOCK` on `.lock` for update, install,
search, list, and run's verification/spawn. A competing operation fails with
`WOULD_BLOCK`; it does not steal stale PID locks. The kernel owns locks through
shared open-file descriptions; final close, exit or fault releases them. This is
an advisory lock, not protection against arbitrary noncooperating uid-0 programs.

The catalog cache is a single file containing `MINIK-PKG-CATALOG-1\n`, a one-byte
signature length, signature, then the exact JSON. Signatures are reverified
when loading it. `.state` is an at-most-8192-byte append-only journal beginning
`MINIK-PKG-STATE-1\n`. Each package has a `P NAME VERSION SIZE SHA256\n`
reservation and, only after completion, a matching `I ...\n` receipt. Conflicting,
duplicate, truncated or malformed records cause an explicit error. Pending
reservations are never reported as installed.

Installation downloads into bounded process-owned memory, verifies size/digest
and ELF before touching the payload, reserves a free name, writes with mode
`0600`, closes, reads back and verifies, changes mode to `0555`, then appends the
installed receipt. It refuses to overwrite a file without a matching pending
reservation. Repeating installation of the same installed version verifies it;
repeating a matching pending reservation retries its payload safely. Upgrades,
remove, dependencies and arbitrary hooks are deliberately unsupported.

There is **no rename/unlink transaction, crash journal, atomic catalog replacement
or power-loss durability guarantee**. The kernel's actual MinikFS protocol is the
only durability mechanism. Interruption during catalog/state writes may leave
invalid metadata and require explicit offline inspection/recovery using a backup;
pkg does not silently reset it. Interruption between executable activation and
the installed receipt can leave a verified executable with a pending reservation,
not an installed-success report. Cached serial rollback protection is not a
hardware monotonic counter and does not survive reverting the disk. Parent
directories and unrelated files are never removed or reformatted by pkg.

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
each package. Paths are relative to the manifest. Example:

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
