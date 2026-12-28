# Native modular PDF Preview

Preview is a separate, read-only ELF client of the existing MGUI v1 desktop
host. The desktop retains its single Display, window, focus and physical input;
Preview owns the PDF objects, font outlines and page raster. This integration
selectively ports the proven client from `1671f1892ecf09748047eb83a983196f3d4902b2`
onto `28bb98cf165267d21ac1a30424679eb8decdd5a1`. The canonical receive-before-timeout
GUI pump and visible-window modal guards are preserved. It does not import the old
window manager, Console experiment, kernel, ABI or user runtime.

## Launch and controls

Stage the stripped `preview` executable at `/data/preview`. Preview is appended
to Applications (index 21), preserving the existing 21 indices, and appended
to the F7 modular panel (key 7), preserving its six existing choices.
The existing host registry index 1 and `--gui preview` startup remain unchanged.

Files opens a selected `.pdf` file, case-insensitively, in Preview rather than
displaying its binary contents as text. The dispatch constructs only
`/data/preview /absolute/file.pdf`, with the existing printable ASCII, no-space,
127-byte path limit. It never interprets a shell command or executes the file.
If a modular client is already open, dispatch explicitly reports Busy and
asks that it be closed first; it does not pretend a different document opened.

The default editable filename is `/data/preview-proof.pdf`; an absolute argument
overrides it. Missing files and unsupported/malformed PDFs show an error and
allow another Open. The default fixture is optional, not silently installed
into an existing user's filesystem.

Open (`o`) edits the filename; Backspace edits and Enter opens it. Prev/Next
(`p`/`n`, PageUp/PageDown) navigate, Minus/Plus zoom, Width (`f`) resets
fit-to-width, and arrows scroll. The PDF fills the available width inside the
eight-pixel content margins; taller pages scroll vertically. The minimum window
is 272x160. Width remains subject to the existing zoom range: the displayed
minimum is 0.05 times the raster-presentation scale, and the maximum is 4.0.
Extremely wide or narrow pages therefore are not guaranteed to fill the width.
Local red Close exits the
client, unmapping its owned document/raster/heap and releasing its descriptors.

## Actual renderer and limits

The MIT `pdf-toolkit` object/page/content interpreter is vendored at upstream
`2571f0420fc33535408fcb827c54345975aac699`. `ttf-parser` reads static TrueType
outlines; `tiny-skia` rasterizes positioned glyphs, paths, fills, strokes and
clips. Shared image code is taken from the **current** Browser/Photos tree:
its GIF, bounded-ratio and other existing changes are retained. The only image
module change is the Preview-only SVG gate needed when importing that module
without the rest of `minik-apps`.

Supported cases include multipage page trees, classic/stream cross references,
object streams, bounded Flate/ASCII/LZW/RunLength filters, solid paths and
cubic curves, static TrueType text, embedded Identity-H CIDFontType2, raw
image samples and RGB/grayscale JPEG. The open-licensed DejaVu Latin subset
is a width-matched substitute for nonembedded fonts, not exact Standard 14
typography or Adobe compatibility. No PDF is rasterized or preconverted on
the host. Only one real page is rasterized, into a clipped/scaled maximum
256x256 source raster, with no whole-document bitmap cache. The host presents
that raster over the proportional full-width destination using nearest-neighbor
sampling, with at most rounding to a destination pixel at the lower edge.
The status explicitly labels the source width and nearest sampling. Neither
fit-to-width nor scale 2 is a higher-resolution PDF-font claim.

Encrypted documents are refused before authentication/decryption. Unsupported
font programs/glyphs, CFF/Type1, variable fonts, CCITT/JBIG2, image masks,
unsupported colors, gradients/shadings and nonnormal blend modes are errors.
Any interpreter recovery or missing-font warning rejects the page. Errors
replace the page frame and appear visibly and on stderr, never as a silent
blank/partial success. Stdout is reserved for MGUI packets.

Bounds are unchanged: file 256 KiB, fallback font 64 KiB, 128 pages,
2048 objects, reference/nesting depth 16, 8192 tokens/operations, 256 KiB per
decoded stream, 1 MiB cumulative decoded bytes, 4 MiB decode work, four clip
levels, 16 images and 64 KiPixels per image. JPEG scratch tries
64/128/256/512 KiB only on Capacity; Busy/Format is not retried. Flate checksums
are validated. Large decoder/font tables and I/O buffers are owned allocations,
not large automatic arrays. Stacks remain 64 KiB.

Preview defaults to the existing 512-page process quota. Only an explicit
`--desktop-profile` requests the existing 2048-page opt-in; the host never
adds it to the Preview launch. Larger PDFs can fail the documented budgets.
The modern desktop host itself uses its existing explicit desktop profile in
the integration proofs; no claim that the full modern host fits 512 pages is
made. Neither kernel quotas nor ELF loader limits are raised by this port.

### Page dimensions and the viewport budget

The viewport-aware display-list entry point checks the bytes of the actual
viewport allocation, not an imaginary full-page bitmap. This allows ordinary
612x792-point page geometry without raising the 256 KiB raster budget. The
legacy full-page display-list entry points retain their original full-page
size guard. Stream, image, operation and process limits remain unchanged.

A genuine native capture of an original, short Letter-size technical note
exercises text, two columns and vector bars with the default 512-page client
quota. This is not evidence that arbitrary dense papers fit that quota: a longer
original article exhausted the process budget, and a second exceeded a checked
allocation limit. Those failed attempts are retained separately. The viewport
correction does not remove either limit or silently replace document content.

### Optional scaled-surface protocol

Drawing opcode 7 carries a destination rectangle and exact source dimensions.
Capability bit 4 enables it; legacy Surface retains its 256x256 destination
restriction. Source transfer/storage is still at most 256x256 RGB565, with
64 pages for the host's two buffers, contiguous row validation, one combined
legacy/scaled reference and atomic front-buffer commit after full frame
validation. No destination-sized framebuffer is allocated.

Preview explicitly requests bits 4 and 2 (scaled presentation and async paint)
on its first Configure. It sends a legacy text-only negotiation frame, waits
for the host's Ping acknowledgment, then requests Paint before sending scaled
content. A host without those capabilities rejects the request; Preview logs
the required support rather than claiming fallback compatibility. Bit 4 by
itself does not imply async paint or CloseGuard.

The separate chrome-reuse candidate remembers only the identity and availability
of the host's committed surface. Editing the path, focus, pointer motion and key
release still acknowledge their normal event credit, but do not parse/rasterize
or resend an unchanged page. Open, page/zoom actions and viewport changes
invalidate that identity; a failed page removes the surface reference. No extra
page raster is retained in the client. Entering path editing preserves an
existing failure diagnostic without reinterpreting the failed page. Initial
fit still performs two PDF renders (page measurement and final raster), with one
surface upload; unchanged chrome credits perform neither. The host can still
repaint the unchanged surface area: this is not a new partial-damage protocol or a native latency
acceptance claim. The frozen fit-width captures predate this optimization.

Validated scaled destination bounds participate in retained-list damage,
including surface-pixel changes with an unchanged drawing operation. Sampling
is relative to the original destination before row clipping. Existing
generation/sequence/view checks, receive budgets, eight-channel host and app
registry are unchanged. Focused tests cover source bounds, truncated records,
missing capability, mixed references, edge sampling, proportional layout,
scroll transforms, retained damage and the legacy geometry guard.

## Build and staging

`make pdf-preview` builds the separate native package; `make optional-apps`
also builds it. Package-only size overrides are confined to that command,
not global release profiles or LTO. The binary is
`target/x86_64-unknown-none/release/preview` (not `minik-preview`).
Strip a separate distribution copy with `x86_64-linux-gnu-objcopy --strip-all`.

The reproduced Rust 1.85.1 build uses `minik-storage-dev`, `--pull=never`,
`--network none`, and `bash -c` (a login shell would replace the toolchain PATH).
The established offline registry is
`/Users/sancheza/Adobe/copilot-worktrees/minik-pdf-preview/build/preview-vendor`,
mounted read-only at `/preview-vendor`; no Cargo-home write or network is needed.
Pass Cargo:

```text
--config 'source.crates-io.replace-with="vendored-sources"'
--config 'source.vendored-sources.directory="/preview-vendor"'
```

Native flags are `--cfg poly1305_backend="soft"`,
`-C link-arg=-Tuser/linker.ld -C relocation-model=static -C code-model=small
-C no-redzone=yes`. See `make pdf-preview` for the exact package-size overrides.
For focused host tests use the same offline configuration and
`cargo test --locked --offline -p minik-apps -p minik-preview
-p pdf-toolkit-text -p minik-gui --lib -- --test-threads=1`.
The shared image codec is intentionally single-flight.

`tools/finished-apps.py` stages `/data/preview` from its distribution directory.
`--preview-pdf` optionally stages a real PDF as `/data/preview-proof.pdf`.
The original two-page fixture is `packages/preview/fixtures/multipage.pdf`,
SHA-256 `add0de227761d34fd9acd5331323322245983165feba27179ad8db437618aa68`.
It contains Flate TrueType/text streams, independent vectors and an original
32x24 JPEG placed at 64x48 PDF units. `tools/preview-fixture.py` authors these
original fixtures, never screenshots or rendered pages.

Complete PDF/font/shared-codec notices and licenses are concatenated into the
existing `THIRD-PARTY-NOTICES` payload; no extra filesystem node is allocated.
On the existing 32-node V4 release, adding an ELF and a fixture can exhaust
the reserved free-node budget. Staging does **not** lower its existing
eight-free-node startup guard or remove data. Expanded new-image V5 composition
is the final integrator's separate responsibility, not an in-place conversion.

## Modern-cut proof

`tools/preview-native.py` copies an approved ISO into its own new evidence
directory, formats new private disks and uses only isolated QEMU processes.
It checks real page-one vector/stroke/glyph pixels, page-two JPEG quadrants
and geometry, zoom/scroll/Fit, four quiet MGUI seconds before local Close,
new-PID reopen through F7 and Applications, and actual mixed-case Files PDF
dispatch. With `--errors` it also checks visible errors for genuine encryption, unsupported
operators and decoded-stream limits, recovery to the original document, exact
live free-page/PID/FD restoration, and exact global F10 restoration.
Every capture is a real QEMU PPM with a lossless PNG copy, not a mock.

`tools/preview-core-native.py` separately checks both page pixel hashes,
specific rejection reasons and exact per-case reclamation through the actual
native CLI diagnostic. `--proof` renders and exits; it is not the GUI launch.
The genuine encrypted fixture uses public test credentials and is rejected;
it is not a recommendation to use its legacy encryption algorithm.

### Frozen canonical-main integration evidence

The tested source is `a6795d9` on canonical `28bb98c`, not the earlier b32
proof host. Build outputs and evidence are retained under `build/preview-modern/`;
`manifest-main28.json` records full source, ELF, ISO, disk, serial, result and
capture identities. These are isolated integration proofs, not a claim that the
final composed release disk has already been published.

| Artifact | Bytes | SHA-256 |
| --- | ---: | --- |
| `preview-main28.elf` | 1024224 | `e94aca552a6c454d37f683503320b9793d2908117c59f8c23d0cb14ab612dfca` |
| `minikwm-main28.elf` | 1490952 | `fb2661d7bd8658e1b341924c84236653b4c9b2137de6e5514c01f7e87d8592f0` |

Preview remains 24352 bytes below its 1 MiB cap. The desktop uses its existing
2 MiB loader allowance; this port changes neither limit.

| CPUs | Physical display | Evidence directory | Live free pages before/after each local close |
| ---: | --- | --- | ---: |
| 2 | 1280x800 | `main28-2/pdf-modern-hpxd7k00` | 27907 / 27907 |
| 4 | 1280x800 | `main28-4/pdf-modern-ssg5t5cq` | 27891 / 27891 |
| 2 | 2560x1600 | `main28-hidpi-2/pdf-modern-823gzc2c` | 27829 / 27829 |
| 4 | 2560x1600 | `main28-hidpi-4/pdf-modern-dcp7163v` | 27813 / 27813 |

All four use 128 MiB, unchanged 64 KiB stacks, explicit host 2048-page and
default client 512-page profiles. All pass actual two-page vector/TrueType/JPEG
pixel checks, zoom/scroll/Fit, four quiet MGUI seconds before Close, fresh-PID
reopen, F7 and Applications launch, and actual mixed-case
`/data/pdfs/document.PDF` dispatch from Files. Each of three local closes restores
the exact live page count and three-process/three-descriptor baseline; both
global F10 exits restore the shell's exact free-page baseline. Every owned QEMU
exits through the expected halt status.

The 1280x800/two-CPU case additionally types genuine encrypted,
unsupported-operator and decoded-budget paths, checks visible error pixels,
then recovers the original PDF in the same live client. The other three cases
do not repeat that optional error sequence. All 40 captured PNGs were
independently hash-checked and compared byte-for-byte in RGB to their genuine
QEMU PPM originals; no page was rendered on the host.

The same byte-identical Preview ELF also passes native CLI golden pages
`d880d77dddc4264d` / `b6d68a8ddd49ee5e`, six specific rejection cases and
exact per-case reclamation on two and four CPUs, retained in
`core-2/pdf-cli-w99f4yq3` and `core-4/pdf-cli-qwu847tp`.
Selected host libraries pass 356 tests, with eight existing ignored cases.
Earlier b32 proofs and failed harness-only attempts remain separate and are
not relabeled as this canonical run.
