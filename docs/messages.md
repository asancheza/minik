# Native Messages

Messages is an independent ELF client of Minik's native window manager, not a
window-manager built-in, framebuffer owner, web demo, or local echo. It exchanges
real IPv4 TCP messages between configured Minik peers while the app is open.
There is no SMS, iMessage, WhatsApp, provider, cloud service, discovery, background
daemon, notification service, TLS, or end-to-end encryption. Use only on a trusted
local network. Display names and configured numeric IDs are **not authenticated**.
Do not expose its listening port publicly.

## Native interaction

The content surface supports 320x400 through the frozen SDK's 1280x800 logical
maximum, including scale 1/2. The production host opens an 800x600 content area
at (161,100) inside its ordinary window. Applications and F7 launch the actual
`/data/messages` client; no SDK-probe replacement is required.
Click **Setup** and enter `ID PORT NAME`, for example `1 4040 Alice`, then Enter
or Save. Identity can change only before adding peers or messages. Click
**Peers**, **Add peer**, then enter `ID IPv4 PORT NAME`, for example
`2 10.0.2.2 4402 Bob`. Both guests must configure each other's distinct IDs.
Select a conversation from Peers. Type into the composer; Backspace removes an
entire UTF-8 character. Enter or Send queues the draft. Retry explicitly grants
failed messages another bounded set of attempts. PgUp/PgDn scroll history;
click Earlier to move back, or Latest to return to the newest text.
One shared draft survives conversation selection and reopen.

The refreshed interface has active navigation tabs, initials avatars, selected
conversation cards with genuine last-message delivery state, and separate
Send/Retry/Latest buttons. Colors follow the host's light/dark preference.
Messages wrap inside one rounded bubble instead of separate line-shaped strips;
own bubbles are blue with white text, while incoming bubbles use the themed card
background. The unencrypted-network banner and unverified-peer label stay explicit.
Pending, failed, and saved-ACK delivery are distinct. Send syscall success
never means delivered. UTF-8 message data is preserved on the wire and disk;
the frozen ASCII font displays unsupported characters as `?`, never pretend
emoji or iMessage glyphs. The composer and settings editor preview up to two lines;
the complete bounded text is retained and sent. Message bodies wrap by character
and explicit newline. There are no read receipts or fabricated wall-clock
timestamps: only the existing monotonic clock is used for connection/retry
deadlines, not a cross-reboot wall-time label.

## Transport and limits

There are at most four configured peers and 64 total retained records across all
conversations. Each body is 1..512 UTF-8 bytes and each display name 1..32 bytes.
A draft is at most 512 bytes; the separate settings editor is at most 96 bytes.
History is not evicted: at capacity, incoming/outgoing additions fail visibly
instead of destroying deduplication state or silently truncating data. This MVP
does not include a history-delete/compaction UI.

One listener (backlog two), one accepted connection, and one outgoing connection
bound socket ownership. The app services the GUI pipe before the next network
pump. Accept/receive are zero-timeout operations; the frozen kernel rejects
zero-timeout connect and cannot send nonempty TCP data at timeout zero, so each
connect/send has an explicit **100 ms** positive timeout outside GUI frame
processing. Each send step is at most 512 bytes; a pump can service incoming and
outgoing steps. Receive/transmit scratch is 569 bytes per direction. There is no
FD polling of TCP handles and no hidden blocking `send_all`/`recv_exact` loop.
The GUI-pipe poll is 10 ms, an accepted/ACK exchange has a five-second deadline,
and outgoing retries are spaced by at least one second, limited to three
persisted attempts. Reopen does not reset attempts. Only the Retry action resets
failed records. Storage syscall latency is not claimed to be bounded by 100 ms.

The MNET protocol is little-endian, version 1. A connection carries one DATA and
its ACK; remaining connection bytes are not a multi-message stream.

| Offset | Field |
| --- | --- |
| 0..4 | `MNET` |
| 4 | Version 1 |
| 5 | DATA 1 / ACK 2 |
| 6..8 | Total frame bytes, including header |
| 8..12 | Sender node ID, nonzero u32 |
| 12..20 | Message ID, nonzero u64 |
| 20..24 | Reserved zero bytes |
| 24.. | DATA: name byte-length, name UTF-8, body UTF-8; ACK: no payload |

The receiver validates header/type/version/reserved bytes/lengths/UTF-8, rejects
unknown configured IDs and duplicate IDs with different contents, and persists
before ACK. Exact duplicates are acknowledged without another record. The sender
requires an ACK matching the configured peer and its exact outgoing ID before
persisting Delivered. Node names do not establish identity. IDs are monotonically
allocated from persisted local settings, not timestamps or random-security IDs.
Invalid, truncated, expired, full, or disconnected exchanges produce explicit
errors; pending/failed content remains available.

## Persistence and lifecycle

`/data/messages.history` is an explicitly bounded version-1 MMSG snapshot
(maximum 40,960-byte read buffer), containing identity, peer settings, next ID,
selection, draft, all retained records, attempts, and delivery state. A trailing
64-bit FNV checksum detects accidental corruption, **not malicious modification**.
A separately initialized candidate is decoded before replacing live state.
Unknown/corrupt/oversized/unreadable files are preserved and editing/networking
blocked rather than replaced with an empty successful history.

Writes create a distinct staging file, completely write/close it, flush storage,
rename it over the destination (or rename-no-replace for a new file), then flush
again. The destination is never truncated. A marked read-only destination is
respected even when launched as root. Failed pre-rename durable mutations are
rolled back; a draft that could not save remains visible. Failed post-rename
flush is explicitly reported as **durability unknown**, not rolled back or
acknowledged as durable. Network activity pauses until the user explicitly
retries the flush. This is not filesystem CAS, private-mode storage, encrypted
storage, or protection against concurrent external editors.

Large model/candidate/snapshot/link storage is initialized directly in typed owned
pages, not returned as stack arrays. Socket Drop and arena Drop reclaim their
exact ownership. No page quota, stack, kernel ABI, global optimization profile,
or toolchain has been raised.

The default binary builds against frozen `92c2cbd`/MGUI wire 1. It receives and
persists without keyboard input, but only paints on normal host event credits.
**Do not describe that default as input-independent live presentation.** The
`messages-async` build requires the GUI owner's optional SDK/host prerequisite
`1bd195afdfe71103cceae06c9419e59f5c680c1b`, successor of `96a0bb4`.
It negotiates capabilities 3 on first Configure, acknowledges Ping, coalesces
invalidate, and paints only on authorized Paint/input credits. The host grants
Paint with its existing 250 ms minimum cadence; the client invents no opcode,
periodic tick, or unsolicited frame. Guarded Close saves the draft and accepts
only after successful durable save; save/flush failure cancels Close visibly.
After Accept the client stops pumping/invalidation while awaiting terminal Close.
Legacy Close is terminal and does not provide this optional unsaved-draft guard.

## Native production build and proof

Build the default frozen client with Rust 1.85.1 and the existing native flags:

```sh
CARGO_TARGET_X86_64_UNKNOWN_NONE_RUSTFLAGS='-C link-arg=-Tuser/linker.ld -C relocation-model=static -C code-model=small -C no-redzone=yes' \
cargo build --offline --release --target x86_64-unknown-none -p minik-apps \
  --bin minikwm --bin messages --features web-fonts,messages-async
cargo test --offline -p minik-apps --lib messages
```

The composed desktop uses the canonical guarded-close SDK, pipe poll/nonblocking
runtime and the `messages-async` feature for input-independent repaint. It
launches with explicit `--desktop-profile`; the kernel/global defaults remain
unchanged. Use the existing offline `minik-storage-dev` image with QEMU and
objcopy. The old private build wrapper and probe-replacement patch are not part
of this production integration.

```sh
python3 tools/messages-native.py \
  --iso /path/to/composed/minik-1280.iso \
  --host /path/to/composed/minikwm --client /path/to/composed/messages \
  --evidence build/messages/final-native --cpus 2 --scale 1
```

Repeat with CPUs 4 and with scale 2 plus the actual frozen 2560 ISO. The runner
formats its own new disks and starts two distinct 128 MiB guests. Both guests
have independent user-NAT interfaces and intentional loopback host-forwards:
guest A's 4040 is host 4401, guest B's 4040 is host 4402. A connects to
`10.0.2.2:4402`; B connects to `10.0.2.2:4401`. There is no public service,
host echo substituted for a peer, or existing UTM/disk configuration modification.
Native PS/2 input configures and sends both real guest messages. Additional
synthetic host packets separately exercise partial frames, dedup and rejection.
The runner checks actual received text glyphs in QEMU pixels without input to
the receiving guest, saved ACK, peer-down/retry, quiet/no-frame flood,
halt/reboot/reopen history/draft, zero global open sockets after exit, and exact
free-page recovery. Read-only/corrupt/oversized storage probes deliberately damage
only a separate copy of an already stopped synthetic disk.

PNG conversion is lossless from QEMU PPM, never host-composited. TCP captures
are kept inside each unique proof directory, not overwritten by later runs.
Each successful
profile records source/client/host/ISO/stopped-disk/PNG hashes and the observed
arena allocation. A passing protocol/model test is not a native guest proof.
No fault-injected post-rename flush, public-network security, hardware/UTM,
FPS, or unread-notification claim is made.

## Composed desktop acceptance

The production 1280x800 composition passed the complete two-guest native runner
with both 2 and 4 CPUs per 128 MiB guest. Both use host SHA-256
`04c50800aa78d0be08704db34b447807c80f4fdb187249bb8251ba8792f47448`,
Messages `bb667e5fad475dbf24c4a8dc9586b34129b7997f69e8f7074f832c6dd7db47d8`
and ISO `46074fc29a05e67776936a3a43e2e6717fd137757b8f0a5c57bc11ccc0c35199`.
Each run checks eleven actual message/card/draft captures, saved ACKs, input-free
repaint, malformed packet rejection, retry, reboot persistence, storage rejection
and exact memory/socket recovery. These are QEMU production-registry checks,
not public-provider, encrypted-messaging or UTM hardware claims.

## Historical private-unit native evidence

All four refreshed-UI profiles passed with the same 74,832-byte independent Messages ELF,
SHA-256 `1d246363fc869c7893dea1204dd6519736e8bc1170b1977a04017be3f59a786d`,
and the 1,044,240-byte private host,
SHA-256 `28f18093593d16c79203847af1734f86968124a1adf1ad9d245a007df4544e05`.
The host has 4,336 bytes of unchanged executable-cap headroom. The client uses
the unchanged default quota and a 113,896-byte / 28-page typed arena; the host
explicitly opts into its existing 2048-page profile. Native disassembly has no
arena-sized stack reservation (the largest function's explicit reservations
total less than 10 KiB); the 64 KiB stack remains unchanged.

| Actual pixels | CPUs per guest | Guest A free pages before/after | Guest B free pages before/after | Proof directory |
| --- | --- | --- | --- | --- |
| 1280x800 | 2 | 28064 / 28064 | 28048 / 28048 | `native-1-2-3pqdt0lt` |
| 1280x800 | 4 | 28016 / 28016 | 28016 / 28016 | `native-1-4-cjkut8w4` |
| 2560x1600 | 2 | 28046 / 28046 | 28046 / 28046 | `native-2-2-_nk1ni_w` |
| 2560x1600 | 4 | 28014 / 28014 | 28014 / 28014 | `native-2-4-cw5sgvos` |

Each profile uses two distinct 128 MiB guests. Every checked host exit/reopen and
real guest halt/reboot recovered its own measured baseline; `ip sockets --all`
reported no remaining global sockets. Host reclaim diagnostics also retain exact
process/FD ownership checks. All profiles passed saved-ACK bidirectional native
input, input-free receive presentation, quiet/no client-frame flood, fragmented
and duplicate packets, conflict/unknown peer/version/length/UTF-8 rejection,
UTF-8 preserved with explicit fallback pixels, peer-down/retry, and genuine
history/draft reboot/reopen. Separate stopped-disk copies passed read-only
rollback with unchanged snapshot checksum, preserved corrupt file, and oversized
streamed-file rejection. Eight focused model/codec/view tests passed, including
512-byte UTF-8 bodies across all 64 retained records without frame overflow,
actual control hit regions, and two-line composer preservation. Frame validation
covers every page in both themes; the native guest profiles use the private
host's default dark theme. Capture checks verify actual message and delivery-status
glyphs in the same image, not merely an early body repaint. Footer controls leave
space for the native font's 16-row glyph cell so status descenders do not overlap.

The default frozen-SDK build separately compiles to 70,736 bytes, SHA-256
`6f2a9820ea169d101177fcff49655d3a6f8401712f31b183668aeb448196a179`;
the four native presentation profiles above are the optional build, not a claim
about default legacy idle painting.

`docs/messages-proof/` retains the exact four original proof JSON records, the
verified wire/source identity manifest, and three unmodified genuine screenshots:
bidirectional chat at 1280, input-free receive at 2560, and conversation cards.
Full captures, PCAPs, logs, and stopped disks remain under
`build/messages-ui-final/native/`;
their hashes are recorded rather than embedding large VM disks in Git.
`tools/messages-manifest.py` verifies current runtime/proof-runner source, both
ELFs, every PNG and stopped disk, all four profiles, and actual TCP DATA/ACK
payloads for both native sends in each original guest capture before producing
the final manifest. No synthetic host injection is counted as either native send.

The `--storage-probe` command is a destructive verification harness, not an
application action: it deliberately corrupts `/data/messages.history`. Never
invoke it on a disk containing real conversations. The native runner invokes it
only on its separately copied, synthetic, stopped proof disk.
