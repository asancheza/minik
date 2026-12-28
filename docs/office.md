# Minik Office

Office is a separate native x86-64 ELF client of the Minik desktop, not a
window-manager built-in, web page, LibreOffice port, or Office-format emulator.
Docs and Sheets share one external window. The production Office launch opens
a 980x640 logical work area (982x681 including desktop chrome), positioned at
(160,60) on the 1280x800 logical desktop; HiDPI scales it by two. It remains
an ordinary resizable desktop window, not a fullscreen takeover.
At widths of at least 800, document body text grows from 12 to 16 pixels and
spreadsheet values from 8 to 12 pixels. Eight responsive spreadsheet columns
fill the spacious window; compact cells remain 78 pixels wide.
Smaller resized windows retain the compact layout and draft protection.
The Office client uses a macOS-inspired neutral presentation:
a centered filename, restrained action row, monochrome native badges,
gray toolbars, inset segmented controls and compact color wells.
The Docs/Sheets selector has two real segments; clicking the active module
is a no-op, not another toggle or an unsaved-changes prompt. Docs has a centered
white page with margins, a static ruler guide and highlighted formatting
controls. Sheets has a separate address box and formula bar, centered column
labels, green range selection, and right-aligned numeric results; text remains
left aligned. Icons and labels invoke actual actions; they are not inert
decorations or official Apple/Google assets. Grid backgrounds and rules are drawn
by rows/columns rather than per-cell boxes, keeping dense selected grids
inside the unchanged native frame budget. The tiny-window warning remains
high-contrast and preserves drafts. Desktop fonts and actual native actions
are unchanged; no San Francisco font, SF Symbols, platform blur or exact
macOS replica is claimed. This remains a native client, not a browser interface.
No slides, cloud, macros, network
functions, DOCX/XLSX compatibility, or system clipboard is implemented.

## Editing and files

Docs preserves UTF-8 content and character-boundary caret/selection, bold,
underline, four ink colors, headings, bullet and numbered paragraphs in a
versioned, checksummed native `.mdoc` format. Version 2 preserves the new styles;
version 1 files remain readable and upgrade when saved. Older version 1-only
clients cannot read newly written version 2 files. TXT
import/export preserves content but cannot carry formatting. Click a paragraph
to place the caret; Shift+arrows extends selection, Ctrl-A selects all,
Ctrl-F searches, Ctrl-Z/Y undo/redo. The toolbar applies formatting. The text
capacity is 4096 bytes; history is bounded rather than unlimited. Long lines and
documents scroll with keyboard caret movement; this is not a pagination engine.
The viewport is bounded to 80 columns and 20 rows. After 24 detailed formatting
runs in a frame, remaining text/selection/caret still render, with an explicit
on-screen formatting-simplification warning; native styles remain intact.
Ctrl-B toggles bold and Ctrl-L toggles a list using the same real formatting
model as the toolbar; both participate in undo/redo and native saves.
Home/End move to paragraph boundaries, and Delete removes the next Unicode
character or selection. The footer counts whitespace-separated words, Unicode
scalar values (including whitespace), and newline-delimited paragraphs.
These counts are not byte counts, font glyph counts or a pagination engine.
The spacious layout has a white page on a gray work surface, 24-pixel H1 and
16-pixel H2 titles in bold using the SDK's supported font sizes, and
40-pixel line spacing so heading underlines do not
overlap the following paragraph. Ctrl-U toggles underline. Copy/Cut/Paste
buttons and Ctrl-C/X/V preserve text and styles in an internal clipboard,
including across New/Open; paste and cut are single undoable operations.
Ctrl-R or Replace opens a literal, case-sensitive, non-overlapping Replace All
dialog. Replacement preserves unaffected styles and inherits the match's
first style; an oversized result leaves the document unchanged. It is one
undo step. The document has eight snapshots of history. Numbering is a basic
contiguous paragraph sequence, not a multilevel outline. This remains a
bounded native editor, without tables, images, font families, printing or
Google Docs feature parity.

Sheets has 16 columns (A-P), 32 rows and at most 96 UTF-8 bytes per cell. Arrow
keys navigate; typing replaces a cell, Enter edits/commits, Escape cancels, and
Backspace clears. Shift+arrows and pointer dragging select rectangles; row and
column headers select their cells and Ctrl-A selects the sheet. Ctrl-C/X/V uses
an internal rectangular clipboard, preserving cell types and formula bytes,
without relative-reference translation. Copy/paste/cut/clear are limited to
64 cells per operation; larger selections or out-of-bounds destinations show
an error without changing cells. Ctrl-Z/Y provides eight grouped operations
of history: a rectangular paste or clear undoes in one step. The pasted
rectangle stays selected. The viewport shows at most eight
columns and eighteen rows in the spacious layout, or ten rows in compact windows,
to respect the native frame-operation budget. Rendering, hit testing and keyboard
scrolling use the same cell dimensions.
In the spacious header, click the filename to edit the full VFS path, the app
badge or right-hand module button to switch between Docs and Sheets, or Close
to request guarded exit. File actions remain on the second header row.
Docs undo/redo and formatting are grouped in the rounded toolbar; Sheets
undo/redo and clipboard actions occupy its compact tool strip. Clicking the
Sheets address box invokes the same validated navigation as Ctrl-G.
The ruler is only a visual guide: it does not claim draggable indents or
configurable page margins.
Ctrl-G opens a cell-address field; Enter selects a valid A1-P32 address and
Escape cancels. Invalid addresses retain the current selection and show an
error. The formula bar identifies the selected cell; the footer shows its
stored type. Home/End select the first/last column, Page Up/Down move by a
viewport, and Tab/Shift-Tab move forwards/backwards with row wrapping and
bounded sheet edges. Tab from an edit commits before moving; rejected input
retains the edit and selection. It does not silently discard invalid values.
The spacious toolbar has SUM/AVERAGE/MIN/MAX buttons: in a cell below row 1,
they prepare a formula over that column's preceding rows. With a rectangular
selection they prepare a formula for that range in the cell directly below
its leftmost column; the last row has no room for a result and reports an
error. Enter applies it,
Escape cancels. They do not replace an existing uncommitted edit or promise
automatic range inference across unrelated columns.

Numbers use signed fixed decimal with six fractional places and magnitude at
most 999999999.999999. Multiplication/division round ties away from zero;
`~` marks inexact results. Formulas support arithmetic precedence, parentheses,
A1 references, and SUM/AVERAGE/MIN/MAX ranges. References, cycles, type errors,
invalid formulas, division by zero, overflow and dependency limits produce
visible error values, never invented zero/NaN results. Traversal depth is
bounded at 32; formulas do not call external functions.
Range functions skip genuine blank cells, but do not coerce text. Direct
references to blanks still report `#MISSING!`. An all-blank range has
SUM/MIN/MAX 0 and AVERAGE reports division by zero.

The versioned native `.msheet` codec preserves cell types and formulas. CSV
imports quoted commas, escaped quotes, embedded newlines and UTF-8 strictly.
Imported fields are **inert text**, including leading zeros and `=...`;
importing or accepting an unchanged edit does not execute or coerce them.
A changed cell is parsed as a new explicit input. CSV export is a value/text interchange
format, not a replacement for native formula/type preservation.

New/Open/Save/Import/Export are real VFS actions. Click the path to replace it;
Enter accepts it. Ctrl-S saves, Ctrl-O opens, Ctrl-N creates a document.
Default native paths are `/data/document.mdoc` and `/data/workbook.msheet`.
Import uses the entered TXT/CSV path and then resets to the default native
path. Export creates a sibling `.txt`/`.csv`; an existing export is not
silently overwritten. Malformed, unsupported and oversized inputs leave the
current model unchanged. Read/permission errors are displayed.

## Native constraints and safety

The frozen SDK's text operation accepts ASCII only. Non-ASCII characters are
displayed as explicit `?` markers, **without modifying UTF-8 content** in the
model or saved file. The native desktop's existing fonts render supported
text; no proprietary fonts or full Unicode glyph coverage is claimed.

Saving writes a newly created, uniquely named staging file, closes and flushes
it, then renames it. The destination is never opened with truncate. New files
use no-replace rename. Replacing an opened file checks its fingerprint and
write permission first. This detects ordinary conflicting edits but is **not
compare-and-swap or multi-writer isolation**: concurrent writers between the
check and rename are outside the supported policy. Use a single writer.
Pre-rename failures preserve the old file and draft. A failed flush after
rename is reported as written but durability unconfirmed; the draft remains
dirty, and retry tracks the newly committed fingerprint. No power-loss
transaction guarantee is claimed.

Office-owned New/Open/Import/Exit actions confirm unsaved changes. Switching
modules retains the other model in memory. Office opts into the compatible
optional close capability from SDK/host source
`1bd195afdfe71103cceae06c9419e59f5c680c1b`. Chrome Close and F10 can wait,
cancel while retaining both drafts, or explicitly discard. The dialog also
offers saving the active module; cancel to switch and save another dirty
module. Idle ping replies keep the user decision open, without relaxing the
3000 ms timeout for missing client replies. Accept consumes its credit and
waits for the desktop's terminal Close before exiting. App-owned Exit uses
the same negotiated teardown. Legacy hosts reject the capability explicitly;
Office does not downgrade to unsafe terminal-close behavior. Office does not
enable the SDK's independent asynchronous-paint capability.

The client reserves typed model and I/O arenas in place, with matched unmap
on exit. It uses the default 512 owned-page quota, 64 KiB stack, no allocator,
one SDK event/frame credit, and at most 8192 bytes/256 operations per frame.
No global kernel, stack, quota, profile or display-ownership changes are needed.
Valid windows smaller than 320x400 show a resize prompt instead of terminating
the client. Drafts and negotiated-close controls remain alive; resize to resume
editing, or use Ctrl-S to save the active draft.
The host's existing 32-event queue remains bounded: an overrun is an explicit
transport failure, not buffered unlimited input. The private proof paces long
path/formula input against actual rendered frame acknowledgements.

## Native build and composed proof

From the worktree, using the existing offline `minik-storage-dev` toolchain:

```sh
cargo test --offline -p minik-apps --lib office
cargo test --offline -p minik-apps --lib calculator
CARGO_TARGET_X86_64_UNKNOWN_NONE_RUSTFLAGS="-C link-arg=-Tuser/linker.ld -C relocation-model=static -C code-model=small -C no-redzone=yes" \
  cargo build --offline --release --target x86_64-unknown-none \
  -p minik-apps --bin office
```

The composed desktop registers `/data/office` in Applications and as the second
visible F7 entry. It does not replace the SDK probe or require a private launch
patch. The host needs the canonical guarded-close SDK and descriptor runtime
prerequisites. Build it with `web-fonts,messages-async` for the full app cut and
launch it with explicit `--desktop-profile`; global defaults stay unchanged.
`tools/office-native.py` consumes explicit ISO/host/client artifacts and
creates its own disposable QEMU disks and unmodified framebuffer captures.
Use `--extended --cpus 2`, then repeat with CPUs 4 to check real editing, native
save/reboot and read-only rejection. It never touches existing UTM disks.
Historical owner evidence below describes earlier private hosts and launch
hooks, not current build instructions or the identity of the composed release.

## Composed desktop acceptance

The complete extended runner passed at 1280x800 with two CPUs and 128 MiB using
host `04c50800aa78d0be08704db34b447807c80f4fdb187249bb8251ba8792f47448`,
Office `104533b5d7a19e4f76ee864c99b2c6944eff5763c37f561099134dc9823b3a60`
and ISO `46074fc29a05e67776936a3a43e2e6717fd137757b8f0a5c57bc11ccc0c35199`.
Real input exercised rich Docs editing, styled clipboard/replace/legacy files,
Sheets ranges/formulas/undo/CSV, invalid-data retention, resize/close guarding,
two cold boots and read-only rejection with production F7 reopening. Each boot
and the read-only run recovered exactly 28,306 free pages; the read-only disk
checksum stayed unchanged. This identifies the composed QEMU proof, not an
Office-format compatibility or UTM hardware claim.

## Historical compact-window native evidence

The original compact-window executable source is
`e769f2a3dabd60ccba54182d6e413ba82a95d32c`. The stripped static x86-64
Office ELF is 95,960 bytes, SHA-256
`23c2b9c71ab7868f7b547197427c608198a66a4a30288e304fa80104cb4ef80f`.
The private host is 1,044,240 bytes (4,336 bytes below its limit), SHA-256
`7abf8a3193e34d640c85ebf8b11784e48f15cd190132f15ff2369c3e38aac2a7`.
Rebuilding with the final Office library leaves that host byte-identical:
Office computation is not linked into it.

All four 128 MiB QEMU profiles passed. Evidence directories below are under
`build/office/final-e769/`; each contains source/ELF/ISO/harness hashes,
actual framebuffer PNG/PPM captures and serial logs. Each page count is
identical before launch and after teardown in that particular boot.

| Display | CPUs | Boot 0 pages | Boot 1 pages | Evidence directory |
|---|---|---|---|---|
| 1280x800 | 2 | 28051 | 28051 | `office-1-2-0pxxiuor` |
| 1280x800 | 4 | 28019 | 28019 | `office-1-4-8jyjdjb1` |
| 2560x1600 | 2 | 28051 | 28067 | `office-2-2-616l4dix` |
| 2560x1600 | 4 | 28019 | 28019 | `office-2-4-2kd156ox` |

The extended 1280/2 run also passed genuine drag-resize to a small window,
draft retention and chrome-close cancellation, save/reboot/reopen, reference
updates, SUM, internal formula copy/paste, division/cycle errors, strict CSV
round trips, inert imported formulas/leading zeros, unchanged-cell acceptance,
UTF-8 TXT/native round trips and corrupt/oversized input rejection. A separate
read-only boot preserved the seven-byte dirty draft after failed save, reopened
the original six-byte file and left the entire disk hash unchanged. Its free
pages were 28051 before and after teardown.

A supplementary extended 1280/2 proof at
`build/office/find-final/office-1-2-swt50okl` verified Ctrl-F search for `ell`
in `hello`, exact selected-match framebuffer pixels, unchanged clean content,
and all extended/reboot/read-only cases. Its test-only source revision is
`c4cbcc3d7d25351c6f4118237223f32055be3667`; harness SHA-256 is
`6a09ef1315ac1eeafdc0297c63e67e17923949fd51fc1c672c0a9ea4857ed78c`.
The executable and host hashes above are unchanged. Boot 0 reclaimed
28067 pages, boot 1 reclaimed 28051, and the read-only boot reclaimed 28051,
each matching its own baseline. The earlier four-profile evidence retains
its original source/harness attribution.

The observed Office process owns 115 pages, within its unchanged 512-page
quota. Model/I/O reservations are 19/15/34 pages, initialized in place.
The largest observed static stack subtraction is 3,176 bytes; this is not
a whole-call-chain bound or a claimed runtime high-water measurement.
App tests passed 139 cases, including existing calculator regressions,
with two pre-existing media cases ignored. All seven SDK tests passed.
The release host/kernel/user sources and existing UTM disks remain untouched.

## Verified spacious-window evidence

Source `ef30f0c6a6a85cbfe5024b88e48fd3491c94e25e` passed all four native
128 MiB profiles with a 980x640 client work area. Artifacts are
`build/office/office-large` (95,960 bytes, SHA-256
`25df4d36e957ba7b187b308f0f03f3888dfa81ed3e88b91178cd20bf21abfd77`)
and `build/office/guard-host-large` (1,044,240 bytes, SHA-256
`077df8c472e804d6f96c67ed9c91a14e7152aa2242b1ec35f4b29640793f1af7`).
The private launch hook affects Office only; Calculator and Preview keep their
existing launch dimensions. The release host sources were restored exactly
after the private build. There are no kernel, SDK or quota changes.

Evidence directories below are under `build/office/large-ef30f0c/`.
Every boot recovered its own original free-page count.

| Display | CPUs | Boot 0 pages | Boot 1 pages | Evidence directory |
|---|---|---|---|---|
| 1280x800 | 2 | 28051 | 28051 | `office-1-2-lpxj4o8j` |
| 1280x800 | 4 | 28019 | 28019 | `office-1-4-_7si0zpy` |
| 2560x1600 | 2 | 28051 | 28051 | `office-2-2-z_hz66wo` |
| 2560x1600 | 4 | 28019 | 28019 | `office-2-4-sd1owcq9` |

The 1280/2 extended run also passed Find selection pixels, larger spreadsheet
glyph pixels, save/reboot/reopen, formula/CSV/error cases, resize down to a
240-pixel-high client with draft retention and close cancellation, and read-only
save rejection with unchanged disk hash and exact 28051-page reclamation.
The harness SHA-256 is
`62058964c9bf9b2baf200990ebb9b8d03c0d4a308f2f742e62b158c306690b1e`.
All 140 app tests and seven SDK tests passed (two pre-existing media cases
ignored), including a fully populated 8x12 grid frame and matching mouse/scroll
coordinates. Original compact-window artifacts above remain attributed to
their original sources; they are not relabeled as this larger build.

## Verified enhanced editing evidence

Executable source `f7a66f77f06b3be2767f744168df4b9fe45184b6` adds the
document shortcuts/counts and Sheets address/navigation/function controls
described above without changing either native file format or the close SDK.
`build/office/office-enhanced` is 100,056 bytes, SHA-256
`a92ba03bdf78e8cd6d8cb4cac6fcc391c1fc09b4c81e9007e61b18a75d878c66`.
`build/office/guard-host-enhanced` is 1,044,240 bytes, SHA-256
`16e82dac6ae13e0c63cfbc573e71e3dee4ee85492060afbe8c6f61b1621623e1`.
All 143 app tests and seven SDK tests passed; two pre-existing media cases
remain ignored. The full 8x12 grid still validates within the native frame
budget, including the new function toolbar.

All four profiles passed under `build/office/enhanced-f7a66f7/`, with exact
per-boot free-page recovery:

| Display | CPUs | Boot 0 pages | Boot 1 pages | Evidence directory |
|---|---|---|---|---|
| 1280x800 | 2 | 28051 | 28051 | `office-1-2-nldavkj7` |
| 1280x800 | 4 | 28019 | 28035 | `office-1-4-gm7u9iyf` |
| 2560x1600 | 2 | 28051 | 28067 | `office-2-2-60m1p2_f` |
| 2560x1600 | 4 | 28019 | 28019 | `office-2-4-ot3ngk52` |

The supplementary 1280/2 extended proof at
`build/office/enhanced-final/office-1-2-ow5i4a4c` uses test-only revision
`7869b3ac3802a757ea1a3740e20eb9935c22a9bd`, harness SHA-256
`fa05d48fa8ef27a923f05d6025ddd16d502ebb3b1acafffc5c3fee86858f02db`,
and the identical executable/host above. It verifies actual word-count/list
glyphs, Ctrl-B/L plus undo, Home/Delete plus undo, valid/invalid Ctrl-G,
Home/End/Page Up/Down, committing Tab and Shift-Tab, all four function buttons,
and retention of both rejected Tab input and an existing formula edit.
Save/reboot/reopen, CSV, formula/errors, resize/close guards and unchanged
read-only disks also pass. All three boots reclaim their own 28051-page
baseline. Release host/kernel/user sources and UTM disks remain untouched.
Earlier evidence remains attributed to its original source and harness.

## Rich document and rectangular editing evidence

Executable source `cd75ef932166a0a7bb3d24baa86cd8afc26757f8` adds the
version 2 document format, styled clipboard, replace-all, paper presentation,
numbering and rectangular sheet operations documented above. Native testing
caught and corrected two coupled defects: aggregates must skip genuine blank
range cells, and ordinary navigation must collapse a prior rectangle before
copying a single cell. Undo/redo now report their successful outcome instead
of leaving a stale clear/paste message.

`build/office/office-rich-final` is 116,440 bytes, SHA-256
`6a85321c7dd49526e3dcf7a22d8482fe1c1a9403ada2cc1dc31a2e05d0fc97c4`.
`build/office/guard-host-rich-final` is 1,044,240 bytes, SHA-256
`c377c95a9fdc81292f660bf93475e89f1ba002e9a04b3edbe28bc27b46a37806`.
The host has the unchanged optional close dependency and private launch hook;
no Office model or rendering implementation is added to the host.
All 153 app tests and seven SDK tests pass, with the same two pre-existing
media tests ignored. The largest observed compiled constant stack reservation
is 3192 bytes in `office::main`; this is not a claim about total recursive
stack depth. Native guests retain the 64 KiB stack and 512-page client quota.

All four extended proofs under `build/office/rich-cd75ef9/` pass at
1280x800 and 2560x1600, on two and four CPUs, each with 128 MiB:

| Display | CPUs | Boot 0 pages | Boot 1 pages | Read-only boot pages | Evidence directory |
|---|---|---|---|---|---|
| 1280x800 | 2 | 28067 | 28051 | 28051 | `office-1-2-hrk80mwe` |
| 1280x800 | 4 | 28019 | 28019 | 28019 | `office-1-4-v3l76q5s` |
| 2560x1600 | 2 | 28051 | 28051 | 28051 | `office-2-2-z84zl5a1` |
| 2560x1600 | 4 | 28019 | 28019 | 28019 | `office-2-4-3dx4wm5e` |

Each value is its own before/after matched free-page baseline, not a
comparison between boots. These proofs exercise native version 1 loading,
styled copy/cut/paste with undo, replacement and version 2 save/reopen/reboot,
visible blue heading underlines, numbered paragraphs, rectangular
copy/paste/cut/clear with grouped undo/redo, a range SUM and preserved formula
bytes after reboot. They retain the original reference-update/error, inert
CSV, UTF-8, oversized/corrupt input, resize and close-guard cases. Read-only
disks remain byte-for-byte unchanged. The native client reaches 151 owned
pages in the 1280 trace, below its unchanged 512-page quota.
Harness SHA-256:
`f0ae0870faecea7962c131fd27cffdf44b3414a08ea23adfcc6ee9cf9f1c4c4a`.
Historical and unsuccessful runs remain separate and are not relabeled.

## Native action icons and light interface evidence

Executable source `f44d248d71dee115415a3fc8dd12d7c725fff2ce` introduces
native vector action icons, blue Docs/green Sheets badges, a light rounded
toolbar, active formatting highlights and a white grid with blue selection.
The presentation is Google-inspired, not an exact clone or a claim of Google
service integration. Existing action coordinates, editing models, file formats,
storage, kernel and SDK remain unchanged. Grid rules and selection backgrounds
are drawn in spans to preserve the bounded native frame budget.

`build/office/office-icons` is 120,536 bytes, SHA-256
`8ab523c10103794c9c4e4fddd5734fcedf468a56492c9eb6b91d997db9c1a4ec`.
`build/office/guard-host-icons` is the unchanged 1,044,240-byte rich-unit host,
SHA-256
`c377c95a9fdc81292f660bf93475e89f1ba002e9a04b3edbe28bc27b46a37806`.
All 52 focused Office tests pass, including dense selected grids and compact
resize boundaries. No dependency, quota or stack changes are required.

Both extended native profiles under `build/office/icons-f44d248/` pass,
with 128 MiB guests and exact per-boot recovery:

| Display | CPUs | Boot 0 pages | Boot 1 pages | Read-only boot pages | Evidence directory |
|---|---|---|---|---|---|
| 1280x800 | 2 | 28051 | 28051 | 28051 | `office-1-2-xjxjsj9j` |
| 2560x1600 | 4 | 28019 | 28019 | 28019 | `office-2-4-jk2vscmv` |

Each directory contains `result.json` and genuine native framebuffer captures,
including `04a-rich-document-reboot.png` and `02e-range-copy-paste.png`.
All recorded scenario flags pass: editing, formatting, clipboard, replacement,
range functions, saved formulas, reboot/reopen, resize/close guards and
read-only rejection with an unchanged disk. Earlier four-profile model evidence
retains its original attribution. Harness SHA-256:
`32ee247eab589bb082f21291f3e9caff9ce17315f5ea07de8cb73670cf64376e`.
This private unit does not modify or install into the current release or UTM.

## Refined workspace layout evidence

Executable source `c884e59122e571c9178cb61ddb6ccabdf8112d43` replaces the
spacious icon-and-label rows with a filename-first header, a subdued action
row and compact grouped tools. The filename opens the real path editor;
the module badge/button and Close retain draft confirmation. Docs uses an
816-pixel maximum centered white page, 40-pixel inner horizontal margins,
a static ruler guide and separate editing tools. Hit testing and scrolling
share the new page origin. Sheets has responsive column widths, up to 18
visible rows, a separate clickable address box, a formula bar and green
selection. Numeric values and successful formula results align right; text
and errors align left and remain clipped to their cell.

`build/office/office-workspace` is 124,632 bytes, SHA-256
`110928fd3e138eca954d3a21779867496a25c58718560e4310541c9693d76660`.
`build/office/guard-host-workspace` is the unchanged 1,044,240-byte host,
SHA-256
`c377c95a9fdc81292f660bf93475e89f1ba002e9a04b3edbe28bc27b46a37806`.
All 155 app tests pass; the same two pre-existing media cases remain ignored.
Tests exercise the actual title/path and tool hit targets, centered page,
typed numeric/text alignment, dense selected 8x18 grids, both layouts and
resize boundaries. Model codecs, storage, SDK, kernel, quotas and stacks are
unchanged. Harness SHA-256:
`837c51bd48903adbcf5643504ac7af66841b7ab034d2f76b4dbd8d9f00e17eaa`.

The extended native 1280x800 / 2-CPU / 128-MiB proof passed at
`build/office/workspace-c884e59/office-1-2-hceyq_4q`.
Boot 0 matched its own 28067-page baseline; reboot and read-only boot each
matched their own 28051-page baseline. Every recorded scenario flag passed,
including styled editing, search pixels at the new document origin,
right-aligned numeric glyph pixels, formulas/ranges, save/reboot/reopen,
resize/close guards and read-only rejection with an unchanged disk.
Captures are genuine native framebuffers, including
`01b-rich-document.png`, `04a-rich-document-reboot.png` and
`02e-range-copy-paste.png`. Previous visual proofs retain their own source,
geometry, palette and harness attribution; they are not relabeled.

The matching extended 2560x1600 / 4-CPU / 128-MiB proof also passed at
`build/office/workspace-c884e59/office-2-4-7s3pmmzh`.
Boot 0 matched 28035 pages, reboot matched 28019, and the read-only boot
matched 28035, each against its own before/after baseline. All scenario flags
passed and the read-only disk remained unchanged. It uses exactly the same
source, executable, host and harness hashes listed above. Both guests are
stopped. The current release and existing UTM disks remain untouched.

## Integrated neutral controls

The composed application now includes the frontend-only delta from source
`776932950b19757a4e66a823f37f9e2978ee8b3b`, distributed by the Office owner as
`office-mac-delta-final.patch` (SHA-256
`550893f1fdc70c1d5d296d62df803eb66204491357ce2b4be096fbcd51126a49`).
Only `office_client.rs`, `office_ui.rs`, native palette/button assertions and
this documentation change. The already-integrated storage, models, formats,
SDK, host, kernel, quotas and stacks are preserved.

Spacious windows use a centered light confirmation panel with real
Discard/Switch, Cancel and blue Save buttons; keyboard Y/N/S still works.
Fully obscured spreadsheet cell text is culled behind this opaque panel,
without changing cells or suppressing visible values. The unchanged native
frame budget covers a selected, fully populated 8x18 grid with the panel open.

All 54 focused Office tests pass against the composed source, including active
segment no-op, draft retention and mouse confirmation actions. Earlier native
proofs above retain their original executable, palette and host attribution.
They do not validate this changed frontend in the combined desktop; that
requires a new native run against the integrator's matching host and client.
