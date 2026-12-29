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
The independent [Minik Office client](../docs/office.md) builds as `office`,
with actual Docs/Sheets models, native files and TXT/CSV interchange. It is
outside the signed catalog and opens from Applications or the independent-client
launcher (F7).
The embedded [Voice Memos client](../docs/voice-memos.md) opens from Applications
with explicit shared native microphone capture, local WAV storage, and playback.
Its duration is bounded by the reported filesystem file limit (about 10.9 seconds
for v4 2 MiB files; v4/v5 is required); HOST renders are not Native mic qualification.
Office's staged-save policy differs from the legacy console editors described below.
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
bottom dock, including Video, Mail and a genuine shell. Minimizing retains
state; red-closing Browser, Video or Music releases its resources. F1 opens
Applications and F10 closes the desktop. This is a
launcher for existing native frontends, not an app store.
The opt-in [Screen Recorder](../docs/screen-recorder.md) opens from the brand
menu or Meta+F4. It streams timestamped raw Matroska desktop recordings with
internal PCM, AC97 microphone, separate tracks for both, or no audio; native
runtime/input-routing qualification is still pending. Opening it does not record.
The retained Browser model uses the same bounded mapped-model ownership as
Calendar and Activity Monitor. Its constructor is isolated from the application
dispatcher so opening Browser from Applications does not place large return
values on the existing 64KiB event-loop stack. The mapping is charged to the
unchanged explicit profile and released on red close or desktop exit.
Browser also owns its image/font cache mappings and backing DOM/JS/HTTP arenas.
Borrowers and cached resources drop before the final arena owner, including
failed construction; reopening does not accumulate abandoned mappings.
`tools/js-engine-native.py --desktop-depth-only` checks ordinary/arrow depth-32
errors and exact reclamation against the rich build without applying the
default profile's smaller script-source limits to it.

**Weather** is an additional built-in native WM client in Applications, with
manual city search, shared Open-Meteo forecast cache, C/F units and a pinnable
desktop widget on the existing widget layer. It does not change the signed
optional-application catalog. See [Weather in the desktop guide](../docs/minikwm.md#weather-app-and-desktop-widget-source--host-qualified)
for non-commercial service terms, credits, controls, persistence and the
explicit HOST/native qualification boundary.

### Photos landscape assets

The current native Photos frontend opens `/data/photos`. Stage the six numbered
PNGs from `apps/photos/` there, and retain `apps/photos/NOTICE` separately as
`/data/photos-NOTICE` so attribution is available without appearing as an
unsupported seventh image. Do not overwrite existing user photographs.
These licensed scenic derivatives retain their original bytes, dimensions and
CC BY-SA 4.0 credits. Each fits the existing 256KiB image-input and 128Ki-pixel
limits; no decoder, stack or process quota is increased. The HOST regression
decodes every distributed image through the current shared decoder. This does
not constitute a new composed native Photos boot qualification.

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

The rich profile can load the four licensed DejaVu fallback outline subsets in
`apps/assets/browser-*.ttf` from the corresponding `/data/` paths. They provide
real regular/bold proportional sans and serif glyphs, including Greek/Cyrillic,
within the existing eight face slots and 256KiB glyph-pixel cache. They are
fallbacks, not exact Arial/Times/SF faces, and do not supply CJK/Indic shaping.
See `apps/assets/NOTICE.md` and `browser-fonts.json` for licensing, coverage and
reproduction. Missing files are diagnosed; the default atlas build is unchanged.
Glyph-record pressure replaces cold, inexpensive records and reuses their
pixel blocks when possible; only pixel-pool exhaustion clears the entire rich
glyph cache. This avoids cycling all 128 entries on every framebuffer row of
multilingual text. Coverage still uses exactly the same 4×4 samples: bounded
intersections are sorted once per vertical sample rather than recomputed for
each horizontal sample. The 512-edge and 64Mi work limits are unchanged.
Non-retryable glyph raster failures are also recorded in that bounded cache:
the same excessive outline is not flattened again for every framebuffer row,
and its diagnostic/bitmap fallback remains explicit.
The rich renderer keeps one 8-byte ink band per paint in a 16KiB mapped arena.
It computes actual selected-font bounds once, including glyph overhang and
bitmap fallback, and skips rows outside that band before measuring characters.
Relayout, font/scale changes and navigation invalidate the bands; scrolling
translates their origin without discarding them. The default atlas renderer
uses its known bitmap heights without allocating this arena.

Actual HTML roots start at 16px and bodies inherit their root font; synthetic
fragments preserve the previous 14px body default. Percentage/em/rem font sizes
and em/rem geometry retain 1/64px root precision before integer box rounding.
Transparent text/borders preserve layout without emitting opaque paint.
`auto`/`scroll` overflow on the HTML viewport, or a body whose overflow
propagates to it, uses the existing browser document scroll and retains
offscreen extents/hit targets. Left/right arrows or `h`/`l` move horizontally;
font/image visibility, clipped drawing, fixed targets and history use the same
offset. Real nested scrollers still
diagnose unsupported behavior instead of disappearing.

Rich stylesheet requests use temporary, bounded 1MiB response storage rather
than rejecting otherwise valid 350KiB CSS at the old 256KiB buffer boundary.
Status, MIME, redirected origins, certificate checks and referrer policy remain
checked; oversized responses still fail. The default 96KiB browser buffer and
the 512/2048-page profiles are unchanged. Rich startup explicitly reserves one
512KiB process-lifetime TLS workspace before admitting fonts/images: navigation
reuses it under the existing exclusive TLS lease, zeroizes it between sessions,
and does not discard the previous page to make room for another HTTPS request.
After the connection finishes, bounded image decoding can borrow that same
exclusively idle scratch space instead of reserving another JPEG-plane arena.
It is erased after each borrow; a live TLS session can never lend its memory.
The mapping is reclaimed with the process, not retained across MinikWM exits.
Resource admission checks both resident frames and successful virtual
reservations, including untouched pages. Rich image rasterization reuses idle
TLS scratch without unnecessarily halving the unchanged 512KiB pixel budget.
Explicit UTF-8 and Windows-1252/ISO-8859-1 HTML declarations are decoded within
the existing response buffer before DOM parsing. UTF-8 BOM takes priority over
HTTP charset, then HTTP over a bounded 1024-byte metadata prescan; absent a
declaration retains the existing UTF-8 default. Expansion capacity, invalid
UTF-8 and unsupported encodings are diagnosed before replacing the previous
page, rather than publishing an empty invalid-encoding document. This is not
full HTML encoding sniffing or support for other legacy encodings.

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

### Twelve-site live rendering battery

CSS traversal is iterative: per-node cascade ranks and deferred box lengths do
not remain on recursive frames. Parent inheritance, document order and the
existing 32-level traversal cutoff are preserved without larger stacks or arenas.
The bounded engine supports atomic, shrink-to-fit `inline-block` boxes and
relative `em`/`rem` margin/padding lengths. Physical box spacing uses the final
cascaded font, independent of declaration order. Semantic navigation and
sectioning elements establish block boxes. Screen stylesheet media conditions
include `only screen`, negated bare non-screen media, OR alternatives and
px/em/rem width/height breakpoints and forward range comparisons. Media-query
relative units use the initial 16px font, not the document's root font.
Unknown conditions remain diagnosed; the stylesheet request limits are unchanged.

JPEG/PNG and the first GIF frame share the existing bounded decoder and raster
cache. GIF animation is not implemented. Image maximum dimensions preserve
Resizing preserves a previously decoded raster if a larger replacement fails;
the failure stays diagnosed and does not become a successful high-resolution
decode. The old and prospective mappings share the unchanged raster budget.
Only the same generation/source/density/color/fit may retain that raster, so
source changes or navigation cannot display an old resource. Image maximum dimensions preserve
automatic aspect ratios, HTML image percentage widths are retained, and a
density `srcset` without an explicit 1x candidate includes the image's `src` as
implicit 1x. Explicit 1x candidates take precedence regardless of list order;
picture-source candidates and width-descriptor sets do not acquire that fallback.
Indefinite intrinsic Flex supports auto/percentage bases with grow factors
zero/one using content contributions, without inventing free space. Fixed bases
and larger grow ratios in that intrinsic path still fail explicitly.

`apps/examples/layout_probe.rs` diagnoses original HTML/CSS geometry on the
host using fixed metrics and the shared declared-document decoder. It is not
a rendering reference or native visual evidence. The native stack guard also
measures the inline-block intrinsic path without increasing the 64KiB stack.

`tools/fixtures/web-equivalence-sites.json` contains twelve unchanged public
HTTPS pages, including photography, multilingual positioning, large CSS,
documentation, tables and JavaScript-heavy pages. Capture Chrome references at
1056×446 with an explicit light color preference, rather than inheriting the
comparison host's dark theme; capture Minik at 1280×800 and compare the exact 1056×446 page crop
without scaling. Chrome is only the independent reference, never Minik's engine.

```sh
python3 tools/web-equivalence.py reference --out build/web-equivalence/reference
python3 tools/css-browser-native.py --iso PRIVATE_PROOF.iso \
  --binary SEALED_RICH_MINIKWM --snapshot PRIVATE_FIXTURES \
  --decoder-data build/brotli-dictionary.bin --fallback-fonts apps/assets \
  --evidence build/web-equivalence/native --cpus 4 --profile --scale 1 --phase after \
  --live-urls tools/fixtures/web-equivalence-sites.json
python3 tools/web-equivalence.py compare --native NATIVE_CAPTURE_DIRECTORY \
  --reference build/web-equivalence/reference --out build/web-equivalence/comparison
```

Install `tools/requirements-web-equivalence.txt` on the comparison host.
Use only isolated stopped proof disks: the native tool creates its own guest,
records each requested URL/diagnostic/binary hash and final exact F10 reclamation.
Retained/rejected/partial pages are failures, never visual-equivalence samples.
The comparison command returns nonzero for failed rendering/capture/reclamation.
It also emits a native contact sheet; failed/retained pages are explicitly
labelled, never substituted with the previous website.
Live-source equality is not established, and pixel differences are not
compatibility percentages. SVG effects/references, complex scripts, modern
framework APIs, CSS backgrounds/floats and unsupported layouts can still prevent
equivalence; HTTP200 and a screenshot are not a compatibility claim.

Use the native tool's `--resource-proof` option with `--phase after` and no live
URLs for the focused 350KiB CSS success / greater-than-1MiB rejection and real
legacy-encoding pixels, horizontal pixels, mouse activation, history and exact-exit tests. Run it once
with the default binary/two CPUs, and once with the rich binary/four CPUs and
`--profile --decoder-data ... --fallback-fonts apps/assets`.
For one unchanged live URL, add `--scroll-proof`: two real PageDown captures
must have increasing document offsets and changed page pixels, then PageUp
must return to offset zero. These are additional native interaction evidence,
not replacements for the top-of-page comparison crop.

For the full corpus, `--corpus-scroll-proof` records two PageDown attempts and
return-to-top captures for each loaded page. Native state includes actual
document and viewport heights: offsets must stay within those extents, increasing
offsets must change page pixels, and saturation is allowed only at the document
end. Documents fitting the viewport are recorded as non-scrollable; failed
renderings are explicitly skipped, never counted as successful scroll proofs.
The stricter single-page `--scroll-proof` still requires two increasing offsets.

The recorded twelve-site run is
`build/web-equivalence/polish-reviewed-native/css-after-4-1-tqj23vk9`, with
executed rich ELF SHA-256
`19bad228ca54eafcbabdde9ca3ec6f09313819bfbaa68dd75299dde207fb809c`.
Eleven pages produced native content. All ten loaded long documents scrolled
with changed pixels and returned to the top; example.org fits the viewport.
MDN failed explicitly on Grid placement and its scroll proof was skipped.
Exact exit reclamation was 28329 -> 28329 free pages. The Python image-triggered
CSS stack fault did not recur after replacing recursive style traversal.
Wikipedia's globe and Lua's first-frame GIF now appear. Lua retains its prior
real raster when a larger decode exceeds the existing budget, with an explicit
diagnostic rather than a blank image.

The corresponding fresh light Chrome comparisons and native gallery are in
`build/web-equivalence/polish-reviewed-comparison`, using references from
`build/web-equivalence/polish-reference-all`. The comparison correctly returns
nonzero for MDN; eleven content frames do not establish equivalence. Some
reference full-load events and identical live source bytes were not established.
OpenStreetMap's page now lays out, but its JavaScript/map still does not work.
MDN needs unsupported named/spanning Grid placement and additional stylesheet
admission; floats, tables, SVG effects, backgrounds, complete font fallback and
modern JavaScript still leave visible differences on other sites.

Focused native GIF, legacy-text, horizontal-interaction and exact-exit proofs
are in `build/web-equivalence/polish-resource-default-final/css-after-2-1-si9gude2`
and `build/web-equivalence/polish-resource-rich-verified/css-after-4-1-bf9j89s8`.
The default 512-page build successfully resizes to its smaller adaptive raster;
the rich build proves actual pixels survive a failed replacement. Separate
immutable-kernel runs in `build/web-equivalence/polish-final-gate/rich2-reviewed`
and `rich4-reviewed` execute the same rich ELF on two/four CPUs, reclaim exactly
27984/27952 free pages, and finish with HALT exit 33. Actual kernel dispatch-stack
margins are at least 12192 bytes; no kernel quota or stack was increased.

The subsequent physical-padding correction clamps supported `calc()` results
to zero after resolving the final font, independent of declaration order.
Negative literal padding declarations remain invalid; negative margins remain
valid. The preceding `985066c`/`19bad...` revision is preserved as negative
evidence: its real native padding fixture paints white where red is required.
The corrected rich runtime is
`dfb64d9f04850ca4a26db2f751555fec52f8e49e73d7fedbacaa2d76bcfdf93b`,
at `build/web-equivalence/padding-range-native/fixed-runtime.elf`.
Actual red/green/blue padding pixels and exact resource-exit reclamation pass
in `build/web-equivalence/padding-range-proof/fixed-verified/css-after-4-1-xl0rez0l`
and `padding-range-proof/default/css-after-2-1-mnmlyr7v`, under the unchanged
rich/default limits. Its separate immutable-kernel two/four-CPU gates are in
`build/web-equivalence/padding-range-gates/rich2` and `rich4`; both reclaim
exactly, HALT with exit 33, and retain at least 12192 bytes of actual dispatch
stack margin. The full twelve-site figures above belong to the preceding
runtime, not this targeted padding-correction verification.

The signed-zero follow-up validates literal numeric values before rounding:
`-0px`, `-0em` and unitless `-0` replace preceding padding with zero, while tiny
negative nonzero literals remain invalid. The primary `75d20e1`/`dfb64...`
proof is unchanged; its signed-zero negative fixture is recorded separately.
The successor rich ELF is
`83c1ed714ef8da784c5424ad5d567669050ce862e480af413aaed6be731d8067`,
in `build/web-equivalence/padding-zero-native/fixed-runtime.elf`.
Six actual padding-color assertions and exact exits pass in
`build/web-equivalence/padding-zero-proof/rich/css-after-4-1-y6t5zqo5`
and `padding-zero-proof/default/css-after-2-1-yk36_w1e`.
Separate immutable-kernel gates in `build/web-equivalence/padding-zero-gates`
pass on two/four CPUs, with exact reclamation, HALT33 and actual stack margins
of at least 12192 bytes. No full-corpus rerun or deployment is claimed.

The earlier recorded four-CPU rich run at
`build/web-equivalence/final-native-charset/css-after-4-1-0sy_1hr0` captured all
twelve URLs with binary SHA-256
`fc3d4349b099e7796898d4da7f34da087249ddcadd04951da326e3d9e7970b49`.
Exact F10 reclamation was 28329 -> 28329 free pages. Ten requested pages
produced native page frames; this does not establish functional or visual
equivalence. At that earlier revision Lua decoded its declared ISO-8859-1 document, but its
GIF logo remained unsupported. MDN still fails on Grid sizing/placement and exceeds the
16-stylesheet request limit; OpenStreetMap still fails on intrinsic Flex sizing
and unsupported/over-budget JavaScript.

Fresh light-preference Chrome references and final measured comparisons are
under `build/web-equivalence/reference-light` and
`build/web-equivalence/final-comparison-light`. The comparison correctly exits
nonzero for those two failures. Typography, image formats/SVG, backgrounds,
layout and JavaScript gaps remain in the ten other captures too. Both current
default/two-CPU and rich/four-CPU focused resource runs passed real legacy-text
and horizontal interaction pixels with exact reclamation. Separate unchanged
Apple PageDown captures reached offsets 446 and 892 and returned to zero; lower
sections still expose missing responsive images and blank areas.

### Earlier font proof history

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
