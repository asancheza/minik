# Optional native applications

These eleven packaged static x86_64 Minik-ABI ELF applications live in `apps/`,
not in the kernel or the built-in `/bin` image. They need no Linux ABI, allocator,
or external game assets. Offline builds need the locked `ttf-parser`,
`core_maths`, and `libm` crates in the Cargo cache. The package
manager installs each optional executable at `/data/apps/NAME`; run it with
`pkg run NAME [ARGUMENTS]`. Installing applications requires a compatible
MinikFS v3 data disk and the signed package catalog. They are not aliases for
embedded shell commands and are not installed merely by building the ISO.

The additional [MinikWM native desktop](../docs/minikwm.md) builds as the
disk-only `minikwm` binary in this crate, outside the existing signed catalog.
It uses the actual Limine framebuffer and PS/2 devices, not the serial ANSI
application model below. Its native proof fixture is the `display-probe`
example; neither executable is embedded in RAMFS.
`/data/minikwm browser` adds an own native HTTP(S) graphical text browser with
PS/2 URL/link navigation, back/reload and scrolling, reusing the original
verified network/HTML code. Its bounded synchronous loading and unsupported
web features are documented in the desktop guide. `term` remains the separate
real-shell graphical terminal mode; this does not change the signed catalog.
The shared native desktop now includes functional paged Files, real saved
Settings, Minesweeper/Tetris clients and physical-scale2 rasterization. Optional
VirGL presentation uploads the CPU-rasterized desktop as a real fenced GPU
quad, with explicit original-mode CPU fallback; no hardware Mac acceleration
is claimed. See the desktop guide for bounded disk resources and opt-in quota.
`/data/minikwm --desktop-profile apps` opens the real application grid and
bottom dock, including Video, Mail and a genuine shell. Models survive
hide/reopen; F1 opens Applications and F10 closes the desktop. This is a
launcher for existing native frontends, not an app store.

### Typography boundaries

The document engine retains bounded `font-family` lists and weights, including
inheritance and the existing CSS cascade. `line-height` supports normal,
pixels, unitless numbers, em and percentages. Numbers inherit relative to the
child's font size; em/percentages compute to a length before inheritance.
Font size and signed pixel/em letter spacing retain 1/64 CSS-pixel precision.
Line boxes and interactive rectangles use the same matched font advances as
painting. Unavailable Helvetica/Arial/sans-serif lists use the existing bundled
Inter proportional atlas, with a regular-only diagnostic; other unsupported
families/glyphs retain the mono/Latin bitmap. Neither is renamed as SF Pro.

`apps/src/font.rs` provides genuine TrueType `glyf` metrics,
quadratic/composite outlines and grayscale coverage using `ttf-parser`
(MIT OR Apache-2.0). Its cache borrows caller-owned font bytes, entries, edge
storage and pixels: no heap or static font/glyph arena. Limits are 512KiB per
font, 64 tables, 8192 glyphs, 256px size/dimensions, 512 flattened edges,
64Mi edge-sample operations and 64KiB glyph pixels. Composite traversal is
limited to eight levels and 64 components; point attachment and scaled component
offsets are explicitly unsupported. A cache has at most 64
entries and resets on capacity exhaustion; errors never publish a cached glyph.
Original geometric test glyphs verify distinct advances, quadratics and
composite accent pixels without distributing acquired fonts.

Real native font loading requires the explicit Cargo feature `web-fonts` and
the existing `--desktop-profile` launch option. The default build keeps the
512-page browser without the large decoder/rasterizer backend; requested web
faces fail explicitly rather than producing a false font-loading success.
The rich build rejects browser startup without `--desktop-profile`.
Build it with `--features web-fonts` added to the existing native MinikWM
Cargo command; retain the default and rich executables separately before
another build overwrites the shared target filename.

The rich browser fetches needed `@font-face` resources through the existing
HTTP/TLS client, resolving URLs against the final redirected stylesheet URL.
Thirty-two descriptors, eight mapped faces and eight source attempts per descriptor are bounded; family,
normal style, weight ranges, unicode ranges and media activation are retained.
Declaration-edge comments, including advertised font copyright comments, are
ignored without copying or changing source URLs.
TTF, WOFF1 and WOFF2 containers are supported; variable `wght` and `opsz` axes
affect genuine metrics and outlines. Selected FreeType/Brotli C decoder sources
use a fallible aligned per-operation arena with free-block reuse/coalescing and
bounded traversal, not a host font library or full web engine.
Decoded mappings use their validated actual length. Scratch grows geometrically
from at most 512KiB to at most 2MiB, retiring the previous mapping before retry.
Native glyph caches lazily map 128 records and 256KiB of pixels in rich desktop
mode. Admitted navigation resets faces/pixels; rejected navigation preserves
the existing page. Failed descriptors are not refetched
on every repaint, and style/viewport changes can load newly required faces.

Loading is synchronous; `font-display` timing, CFF/CFF2, italic synthesis,
hinting, OpenType shaping/kerning and point-attached composites remain unsupported.
Glyph origins snap to physical pixels; integer box geometry is not browser
subpixel-layout equivalence. Font, transport and budget failures are visible.
The existing 512/2048-page profiles and 64KiB stacks are unchanged. A measured
static-backend default launch owned 356 pages: its remaining 156 pages could
not satisfy the unchanged 168-page HTTPS preflight. This is why rich typography
is build-gated rather than silently breaking default HTTPS. Content initializes
directly into its existing mapped arena, avoiding a retained 48KiB temporary.
Font admission also reserves the subsequent 208-page desktop TLS/body budget.

Native rich builds generate `brotli-dictionary.bin` in the Cargo build OUT_DIR.
Install its exact 122784 bytes at `/data/brotli-dictionary.bin`; it is public
MIT-licensed decoder data, not a proprietary font. The native reader rejects
missing, truncated or hash-mismatched resources. Stage it with the existing
asset tool (`decoderdata` needs no Pillow), then include it beside the executable
in the normal stopped-disk GUI installation or rich distribution:

```sh
python3 tools/ui-assets.py decoderdata \
  target/x86_64-unknown-none/release/build/minik-apps-OUT/out/brotli-dictionary.bin \
  build/brotli-dictionary.bin
python3 tools/upgrade-image.py stopped-base.img rich-gui.img \
  --add /data/minikwm=build/minikwm-rich \
  --add /data/brotli-dictionary.bin=build/brotli-dictionary.bin
```

Replace `minik-apps-OUT` with the actual generated directory. SHA256:
`20e42eb1b511c21806d4d227d07e5dd06877d8ce7b3a817f378f313653f35c70`.
The default build does not require this asset. No executable decoder module or
host-rendered font image is used.

Resource requests preserve Minik's identity and certificate checks, serialize
illegal request-target bytes normally (`|` becomes `%7C`), and send only a
same-origin origin Referer, without credentials/path/query/fragment. Explicit
no-referrer page/meta/link/redirect policies and cross-origin redirects strip
that context. No hidden fallback font fetch is performed.

`tools/web-fonts-native.py` accepts an explicitly supplied runtime-downloaded
variable font, and checks native variable-weight pixels, proportional layout,
redirect resolution, malformed/404 errors, reset and exact exit reclamation.
No acquired site font is committed. Normal same-origin resource context returned
Apple's advertised CSS and SF Pro Display regular/semibold WOFF2 with HTTP200 in
host probes; genuine decoder tests show distinct advances/pixels for the two
static faces within the unchanged 2MiB scratch cap. This alone is not native
Apple-page rendering evidence or a claim of browser-equivalent typography.
The standalone live Apple probe loaded nine stylesheets and real Apple Legacy
Chevron faces, then exhausted the existing recursive-layout stack before a
finished page. It did not establish SF Pro Display/Text loading. Combined
validation with the separately implemented layout-stack guard and inspection
of the page's selected font families/catalog remain required.
The unchanged cached Apple host probe identifies two concrete causes: trailing
font-face comments previously rejected every SF face, and 18 earlier legacy/icon
descriptors plus 27 normal SF descriptors exceed the 32-entry catalog. Comment
parsing is fixed; the current first-admitted catalog includes SF Pro Display 600
and SF Pro Text 400, but excludes SF Pro Text 600 and SF Pro Icons. Catalog
selection under that unchanged budget remains a separate limitation.

Build using the existing toolchain:

```sh
docker run --rm --network none -v "$PWD:/work" minik-storage-dev make optional-apps
docker run --rm --network none -v "$PWD:/work" minik-storage-dev make check-app-rules
```

`apps/manifest.tsv` maps package names to original binaries in
`target/x86_64-unknown-none/release/`. `2048` uses Rust target `game2048`.
Debug originals must be retained. Package tooling strips separate copies;
do not embed these executables into the kernel or add permanent RAMFS nodes.

## Applications and controls

Interactive programs require console input **and** console output. They reject
pipes and redirected files before entering the alternate screen. Arrow keys
include CSI and SS3 forms. Partial escape sequences do not trap Ctrl-C/quit.
Use an ANSI-compatible terminal at least 80 columns by 24 rows. Terminal/file
content is treated as untrusted: file control bytes cannot inject escape
sequences. No application claims GNU or POSIX compatibility.
QEMU's multiplexed serial console reserves Ctrl-A: press Ctrl-A twice to send
one literal Ctrl-A to the editor (Ctrl-A then x still exits QEMU).

| Package | Usage and behavior |
|---|---|
| `edit` | `pkg run edit /data/file`. Small ASCII/LF/tab editor, maximum 8192 bytes. Arrows move; Ctrl-A/E line start/end; Backspace deletes before cursor; Ctrl-D deletes at cursor; Enter inserts LF. Ctrl-S saves. Ctrl-Q or Ctrl-C quits, with a second consecutive quit required to discard modified text. `q` inserts ordinary text. No Unicode editing, CRLF conversion, mouse, undo, or automatic wrapping. Unsupported input files are rejected unchanged. Long lines scroll horizontally with the cursor. |
| `calc` | `pkg run calc -(2+3)*4`. Checked signed 64-bit integer expression calculator, unary signs, parentheses, `+ - * / %`, standard precedence and left associativity. Division truncates toward zero. Divide-by-zero, overflow, invalid syntax, decimals and scientific notation are errors. Nesting is bounded to 32. Not full `bc`; no variables or floating point. |
| `less` | `pkg run less /data/file`. Reads at most 8192 bytes; j/k or arrows navigate lines, Space/b or PageDown/PageUp navigate 19-line pages, g/G first/last page, h/l or Left/Right scroll horizontally. `/` prompts for a literal ASCII search; n finds the next matching line with wraparound. Long lines are clipped, not discarded; horizontal navigation exposes them. q/Ctrl-C exits. Filename required; not a stdin pager. |
| `sysmon` | `pkg run sysmon`. Live native global free/total physical pages and process PID, parent, numeric state, name, refreshed each second; Space refreshes, q/Ctrl-C exits. `--once` prints a noninteractive snapshot and supports redirection. No invented per-process CPU/RSS figures. |
| `httpd` | `pkg run httpd [/data[/subdir] [PORT]]`, default `/data`, TCP 8080. Sequential, read-only plain HTTP static files; GET/HEAD, exact Content-Length, connection-close framing, `/` maps to `index.html`. Canonical served root must be within `/data`; no directory listing, uploads, symlinks, TLS server, or files outside root. Header cap 2048 bytes, 5-second header deadline, bounded socket waits; malformed framing, control bytes, dot segments, encoded separators and ambiguous/double-encoded paths rejected. ASCII paths without spaces only. q/Ctrl-C stops between connections; a current bounded request finishes first. File changes during a response may abort the connection; no snapshot isolation. |
| `json` | `pkg run json /data/file [--check \| .key.0]`. Strict UTF-8 JSON validation, pretty output, or dot-separated object-key/zero-based array-index lookup. `.` selects root. Keys containing dots/empty keys cannot be addressed by this deliberately small query language. Exact number and string lexemes are preserved, including escapes/surrogates and numbers larger than machine integers; no float conversion. Uses shared `minik-json`, rejects duplicate keys, 8192-byte input, 512 tokens, depth 16, encoded string cap 4096 bytes. No input from stdin. |
| `notes` | `pkg run notes [/data/notes.db]`. Persistent single-file task list: a adds 1-160 printable ASCII characters, arrows/j/k select, Space toggles done, v views the whole selected task, Ctrl-S saves, q/Ctrl-C exits with unsaved confirmation. Maximum total file size 8192 bytes. Format: `[ ] text` or `[x] text`, each LF-terminated. Existing malformed files are rejected unchanged. No deletion/reordering/edit command; individual tasks do not consume filesystem nodes. |
| `mdview` | `pkg run mdview /data/file`. Noninteractive text Markdown reader, 8192-byte UTF-8 input. Renders headings, dash/star lists, quotes, fenced code and inline `[label](URL)` links. Inline emphasis markers remain literal. Non-ASCII UTF-8 bytes and terminal controls are visibly escaped; no link execution, HTML, images or CommonMark claim. Safe to redirect. |
| `2048` | Arrow/WASD sliding, single merge per turn, score, win indication and legal-move loss detection. r restarts; q/Ctrl-C quits. Continue after reaching 2048. Tile arithmetic never wraps; unrepresentable merges are disabled and the score saturates. |
| `tetris` | Arrows/A,D move, Up/W rotates clockwise, Down/S soft-drops, Space hard-drops. 600ms gravity, collision/lock, line clearing, score, game over. p pauses, r restarts, q/Ctrl-C exits. Simplified independent random pieces and 4x4-box rotations without wall kicks, SRS, hold, next-piece preview or level speedups. |
| `sudoku` | Arrows/WASD move; 1-9 enter, 0/Backspace erase, r restarts the fixed puzzle, q/Ctrl-C exits. Givens are protected/bold; conflicts are marked red and completed valid boards recognized. The included puzzle is checked for **exactly one solution** by the host rule test. No unverified random generation. |

Game randomness is for gameplay only, not cryptographic use. Interactive loops
sleep when idle; Tetris uses a monotonic timer rather than busy-waiting.
Native descriptors and sockets are closed on exit; the alternate screen and
cursor are restored on ordinary exit and surfaced runtime errors.

## File safety and bounded limitations

All paths must be absolute, shorter than 128 bytes and contain no whitespace or
control bytes. File reads are checked for a byte beyond the application limit;
an oversized file is rejected rather than silently truncated. File I/O is
chunked below the 4096-byte syscall transfer bound. RAMFS has its own smaller
backend capacity; `/data` is recommended for edited documents and tasks.

Saves are **in place**, not atomic replacements: these editors do not use
atomic rename or general transaction/journal APIs. A failed or interrupted write can
leave a partially overwritten/truncated file. Back up important data first.
The editor/task buffer stays modified on a reported save/flush failure, allowing
retry or deliberate discard; it does not display a false successful save.
Successful `/data` saves include the native storage flush, but this is not a
power-failure transaction guarantee. There is no concurrent-editor conflict
detection. Live/default user VM disks must never be used for development tests.

## Verification

`make check` builds the optional binaries separately, runs the rule tests and
existing guest regressions, installs all eleven through the real signed HTTPS
test repository, then exercises them through `pkg run` in real 128 MiB QEMU
guests. The disposable test-trust ISO is separate from the production ISO.
The installed source disk is stopped and copied to a new image before app
fixtures, failed saves, or full-filesystem tests are applied.

Focused invocation inside the toolchain:

```sh
make image optional-apps
python3 tools/optional-apps.py --install-packages
```

For app-only development, `python3 tools/optional-apps.py` provisions and
installs stripped copies into a private image with the offline image utility
and exercises the actual native disk loader. This mode is not a substitute
for the signed package installation check. An existing stopped test package
image can be checked without modifying it using
`--pkg-image SOURCE --iso build/pkg-test.iso`.

Coverage includes text insert/delete/movement/newlines/save/confirmed quit,
capacity/permission/read-only/full-table and injected real block-I/O failures
with dirty buffers retained, literal pager search and escaped control bytes,
JSON precision/query/errors, task persistence across reboot, all three games,
timed Tetris gravity/pause, nonconsole guards, HTTP GET/HEAD and malformed
requests/timeouts/traversal/header/path bounds, and repeated native resource
reclamation. Rule tests independently verify one-merge-per-turn, collision and
line-clear semantics, checked arithmetic and Sudoku puzzle uniqueness.

HTTP test forwarding must bind **only** `127.0.0.1`; no host port is exposed by
the application build. This server makes data available to its guest network;
do not use it to serve secrets on an untrusted network.
