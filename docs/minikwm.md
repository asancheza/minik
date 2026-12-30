# MinikWM native desktop v1

## Bounded desktop dispatch and layered rendering

The bounded block transport adds `DISPLAY_BLOCK`314 and
`GPU_UPLOAD_BLOCK`315; the old scanline calls remain available. A source
extent, including stride padding, is at most4096 pixels/16KiB and32 rows.
The WM aggregates adjacent row fragments in two mapped pages for default
512-page launches; explicit `--desktop-profile` launches retain the four-page
batch. Wider spans are split without dropping pixels. This leaves room for
startup state without raising quotas or changing the desktop-profile batch.
The WM flushes before switching surfaces/presenting and still samples the
Recorder's final scene.
GPU protocol packets remain within the existing4KiB command bound; this is
not an asynchronous GPU submission or a quota increase.

The common desktop model is capped at three pages. Arcade's larger optional
model is mapped only when opened; Photo Booth's small OFF state stays inline
and opens no camera, worker or TLS arena. Weather checks self/ancestor memory
headroom before touching lazy job/scratch mappings and reports admission errors
instead of demand-faulting the GUI. No default process or stack quota is raised.

The CPU renderer retains the scene beneath the pointer in two mapped pages.
An old-pointer repaint can restore those pixels without rerasterizing clients;
partial coverage is tracked, so an incomplete/stale backing is never reused.
Other CPU damage still uses the existing clipped/occlusion-aware raster path.

`--gpu` now keeps independent backdrop, per-visible-window and foreground
textures, including straight-alpha window shadows and rounded corners. At most
six window textures fit the existing eight-texture limit. Pointer-only damage
updates the foreground, not window content. Unaffected textures and same-size
window handles are retained. Geometry/context changes conservatively repaint
the scene; movement does not yet avoid all window rerasterization. Exceeding
the existing texture/64MiB budget explicitly selects the correct CPU-composed
single-texture GPU path, without changing quotas or dropping windows. Resource
fallback is not retried on every pointer event. While recording, a separate
software composition supplies the Recorder rather than treating transparent
layer uploads as final framebuffer pixels.

The WM replaces its unconditional4ms sleep with `DESKTOP_WAIT`316:
PS/2 readiness, external-client pipe readability/pending writes, a process-local
completion epoch and an absolute timer deadline share one wait. The epoch is
sampled **before** draining work. Input readiness is masked while GUI queues
apply backpressure; queued input is retained rather than dropped or spun on.
The kernel companion also observes the existing graphical-console master.
Notes debounce, GUI transaction/paint/ping deadlines and telemetry remain
scheduled. Active playback/simulation/capture keep their existing servicing
cadence; Store's descriptorless child uses a50ms observation timer. Browser
publishes preview/completion wakeups and contributes its actual JS turn
deadline, with a250ms active-job progress deadline and1s when idle. No idle4ms
timer remains when those active services are absent. The focused Native gates
are recorded below and in [I/O concurrency](io-concurrency.md); they are not
a general input-latency or race-freedom guarantee.
The integrated kernel companion supplies that dispatch and marks only the WM
calling thread interactive; newly spawned workers remain normal priority.
HOST scheduler/job-policy checks do not qualify Native wake latency or fairness.

Pure Rust HOST checks (no C build, guest, ISO or GPU execution):

```sh
CARGO_TARGET_DIR=target/desktop-host cargo test --offline -p minik-abi --lib
rustc --edition 2021 --test kernel/src/gpu_protocol.rs -o target/desktop-host/gpu-tests
target/desktop-host/gpu-tests
rustc --edition 2021 --test apps/src/bin/minikwm/upload.rs -o target/desktop-host/upload-tests
target/desktop-host/upload-tests
rustc --edition 2021 --test apps/src/bin/minikwm/cursor_backing.rs -o target/desktop-host/cursor-tests
target/desktop-host/cursor-tests
rustc --edition 2021 --test apps/src/bin/minikwm/composition.rs -o target/desktop-host/composition-tests
target/desktop-host/composition-tests
rustc --edition 2021 --crate-name minik_abi --crate-type rlib abi/src/lib.rs -o target/desktop-host/libminik_abi.rlib
rustc --edition 2021 --test tools/desktop-layers-host.rs --extern minik_abi=target/desktop-host/libminik_abi.rlib -o target/desktop-host/layers-tests
target/desktop-host/layers-tests
python3 tools/check-recorder-native.py
```

The layer tests execute the real planner against a bounded HOST resource shim;
they are **not** VirGL draws or native presentation evidence. GPU resource
readback and black CPU shadow screendumps alone do not establish that visible
output works.
`tools/desktop-gpu.py` now also requires at least three submitted layers,
captures the actual GTK presented window through its own private Xvfb display,
requires Minik window-control pixels and requires those presented pixels to
change after PS/2 input. `python3 tools/test-desktop-visible-output.py` tests
format decoding and black/generic-output rejection using synthetic HOST
pixels; that HOST suite alone is not Native qualification.

### Native functional qualification (2026-12-29)

The qualified production source is
`7fe7da12c918a5d9541a1cf3d465fd6f46fda3e9`, using the same private ISO
(`9526618f0cba20dda7b379dd680cefd4c6da2565cbbe09fec49f3df8994e64ae`)
and staged WM
(`f73545da45d4ab70084b7d674c564316320321fa07553a7df2ea7729e7176f35`)
for the GPU and Silent video runs, without rebuilding between them.
The 2-CPU/128 MiB guest submitted five independent layers. Separate real X11
captures changed 34,825 displayed pixels after PS/2 input; resource readback,
MDP4 preference persistence, nonblack CPU scanout restoration and a CPU reload
of those preferences also passed. Free-page baselines were restored and the
passing guests halted normally. Earlier incomplete fixture attempts remain
nonpassing evidence.

This was software VirGL: llvmpipe LLVM 15.0.6, Mesa 22.3.6,
`accelerated=no`. Full-scene guest composition took 3876-4476ms
(about 3.9-4.5s), with fenced presentation taking 82-157ms. Cursor-only
composition was usually 3-7ms with one 48ms outlier, excluding presentation.
These guest-side timings are not physical input-arrival latency, and block
upload counters are not total syscall counts. The retained CPU backing covers
cursor damage, not a complete per-window raster cache; geometry changes still
conservatively rerasterize. This is functional qualification, **not overall
fluidity, FPS, physical-host GPU acceleration or UTM qualification**.

Silent video was explicitly selected before Start. Actual recording/saved
indicators were observed, and the newly exported MKV decoded on HOST after
guest shutdown: two real composed-scene frames, zero audio tracks, and actual
Settings/Recorder/wallpaper pixels. Its software capture composition is
separate from GPU presentation proof. See [Screen Recorder](screen-recorder.md)
for the recording scope and remaining audio/timing gates. The global kernel
ticket gate remains; Browser connection reuse is sequential, not parallel HTTPS.

## Weather app and desktop widget (source / HOST qualified)

Open **Applications > Weather**. Click the search field (or `/` / Meta+L),
type a city, and press Enter. Choose one of up to five results with the pointer
or `1`-`5`; country and administrative region disambiguate matching names.
Up to four cities are saved. Selecting a saved city changes both the app and
its widget. **C / F** (or `U` / Meta+U) converts temperatures locally without
another request. **Reload** (`R` / Meta+R) respects the refresh limit;
Escape cancels network work and returns to saved locations.

**Pin** (`P` / Meta+P, also in View) places Weather on the current workspace.
It uses the existing desktop widget layer and global **Meta+W / Control
Center Widgets** visibility toggle, not another compositor or widget service.
The existing telemetry panel remains unchanged. Drag the Weather header,
resize from its bottom-right corner, or close it with its own `x`. The widget
is clamped to the usable display; it appears only on its saved workspace,
behind windows and outside fullscreen. Clicking its body without dragging
opens Weather with the same city. Closing the app retains the shared cache
for a pinned widget; without a visible widget it cancels pending network work.
App-focus workspace changes and Screen Recorder pointer capture also end
widget dragging, queuing the last placement for saving before releasing it.
Minimize/zoom/fullscreen and application workspaces use the normal WM paths.

Preferences are separate from desktop Preferences: `/data/weather.json`
stores cities, selection, units and widget placement/workspace. Bounded raw
provider responses and receipt timestamps are saved as
`/data/weather-ID.cache`. All reads, staged writes, flushes, DNS and HTTPS
run in one bounded worker, never in the WM paint/input path. Storage reuses
the existing fingerprint-checked `office_storage` staged writer. Invalid
preferences are reported and preserved, not silently replaced. Unsaved
changes and failed cache writes remain visible; `S` or File > Retry saving
preferences retries a failed preference write. F10/menu Quit waits for queued
preference writes rather than abandoning them; Escape can cancel a network
load that is ahead of the save. A reported failed save does not trap the user
in the desktop.

The app and widget share one request/model, four cache slots and one worker.
Successful forecasts refresh no faster than once per 15 minutes per city;
errors/cancellation impose a 60-second retry gate, with a two-second global
request-start gate. Search occurs only on Enter, never per keystroke/frame.
The existing `minik_user::http` HTTPS client and `request::Control` enforce
certificate checks, no API redirects, cancellation and a 25-second network
scope; the existing process-wide network lease can report busy if Browser
owns it. Responses are limited to 16 KiB, 512 JSON tokens, 24 hours and seven
days. Null/malformed/unsupported data, HTTP/TLS failures and offline states
are errors, not invented weather. Old cached data remains labelled cached/
stale, with source and receipt time. All forecast times/days are explicitly
**UTC**; conditions are weather-model estimates, not station observations.
At compact sizes detail is reduced to fit. Names are stored as UTF-8; glyphs
outside the existing desktop atlas use its normal fallback.

Provider documentation/terms checked 2026-12-29:
[forecast API](https://open-meteo.com/en/docs),
[city search](https://open-meteo.com/en/docs/geocoding-api),
[licence and model sources](https://open-meteo.com/en/licence),
[service terms](https://open-meteo.com/en/terms).
Data credits are **Open-Meteo / GeoNames**, CC BY, with
[CC BY 4.0 terms](https://creativecommons.org/licenses/by/4.0/).
The keyless **free service is non-commercial only**, including private
personal use; the data licence is not permission to use that service in a
commercial product. No paid endpoint, key, IP geolocation or automatic
location collection is configured.

`cargo test --offline -p minik-apps --lib weather --jobs 2` exercises real,
identified response fixtures, strict errors, C/F conversion, request gates,
cancellation/late completion, shared cache, persisted settings, real app/
widget layout, selection/input and pointer bounds. The fixtures and full
source URLs/credits are in `apps/assets/weather/NOTICE`; no fixture is linked
as a native runtime fallback. `cargo run --offline -p minik-apps --example
weather-host --jobs 2 -- normal 1080 900 OUTPUT.ppm` renders the actual
Weather primitives with the bundled glyph rasterizer. Modes `widget`,
`empty` and `error` are explicit HOST fixtures, not a fake native gallery.
Native-target Rust metadata for the full WM is checked separately. Native
C/TLS linking, guest HTTPS, actual PS/2/compositor operation, VFS durability,
quota/reclamation and reboot/workspace roundtrips still require coordinated
native qualification. No ISO/VM/release artifact is produced by these checks.

## Arcade classics (source / HOST checks only)

The existing desktop Arcade selector now contains thirteen games, including
Chess, Checkers and Solitaire. Open **Arcade**, then **Games** (or `G`).
Left/Right visits every entry; Up/Down moves rows, including the final odd
Solitaire row. Enter/Space selects. At compact heights the popup scrolls its
visible rows with selection; its two header arrows also work with the pointer.
Command-line entry points use the existing dispatcher:
`minikwm chess`, `minikwm checkers`, `minikwm solitaire`, or `minikwm arcade`.

Chess and Checkers start with **two local players**. Click the mode label or
press `N` to alternate between local play and **Human vs light CPU**. White
(bottom) is human and moves first; Black is the optional CPU. The label and
turn/check/result status stay visible. Click source and destination, or use
Arrows and Enter/Space; `X` cancels selection. The CPU is deliberately shallow:
128 candidate pairs per active tick, at most 32 batches per move/jump, with
no recursive search, external engine, service or allocation. Completed moves
are revalidated through the same rules as local input. Capture chains in
Checkers use another bounded batch for each required jump.

Chess supports king-safe legal moves, check/mate, castling (including attacked
transit squares), en passant and all four promotions. Before promoting, choose
`1` (Queen), `2` (Rook), `3` (Bishop), or `4` (Knight) using the figure buttons
or digits; Queen is the default. Original graphical silhouettes replace the
letter blocks: a crossed King, crowned Queen, crenellated Rook, slit-mitre
Bishop, horse Knight and round-headed Pawn. Contrasting shaded White/Black
figures scale with the square board; promotion choices match the moving side.
Board coordinates, selection/focus outlines and a wide-window figure legend
retain mouse/keyboard operation without new fonts, assets or dependencies.
Stalemate, dead material, threefold repetition and fifty moves
without a capture/pawn move end in an automatic draw (no claim dialog).
Repetition uses exact packed positions, including effective en-passant rights,
with at most 101 reversible positions retained.

In Prism Grove, clicking the selected gem again or pressing `X` clears the
selection with visible confirmation. A swap that makes no match releases the
selection without spending a move; clicking a non-neighbour instead selects
that gem as the new source. Neither action changes the board or score.

Checkers is **English/American 8x8**, not international 10x10: men move/capture
forward, kings step/capture diagonally in either direction, captures and
continuations are compulsory, and crowning ends the turn. There is no
longest-capture requirement or flying king. No legal moves loses; 40 moves by
each side with neither a capture nor a man move are adjudicated a draw.

Solitaire is single-player **Klondike draw-one**, with seven tableau columns,
stock, waste and four suit foundations. Click stock (or Space) to draw one or
recycle the waste, with unlimited redeals. Select a face-up card/descending
alternating-color sequence and then a destination column; only Kings enter
empty columns. Foundations ascend Ace to King in suit, accept one card at a
time, and can return their top card to a legal column. `F` sends the selected
card (or keyboard cursor's top card) to its foundation. Exposed hidden cards
flip automatically. Arrows/Enter select cards, `X` clears selection and `R`
shuffles a fresh deal; four complete foundations win. Deals are shuffled, not
guaranteed solvable; there is no undo, automatic solver or persistent disk save.

`P` pauses/resumes and `R` restarts (preserving local/CPU mode). Switching
games, opening the lower menu or losing desktop focus keeps the full model
and suspends CPU work using the existing pause lifecycle. Returning to a
paused game requires `P`; there is no catch-up CPU burst. Current-game
selection, a pending capture chain/promotion choice, a partly scanned CPU
move, all Solitaire piles, and the original games' notes/RNG are retained.

All thirteen views use the client rectangle rather than the old maximum
cell/pitch caps. Boards center and grow within width and height while keeping
square cells; Breakout preserves its playfield aspect ratio, Tetris centers
its board/HUD group, and Solitaire keeps card proportions with adaptive
tableau overlap. Wide board-game windows use spare side space for controls.
Drawing and pointer input share layout calculations, including the resized
buttons and Solitaire's exposed card slices. Very small clients show an
explicit enlarge message rather than overlapping piles; a 19-card Solitaire
column needs more height than an initial deal (HOST exercised at 320x360).

HOST validation uses the library's existing model/Painter tests at normal,
wide and compact sizes, plus the real desktop Arcade dispatcher compiled
against a **HOST-only allocator/logging shim**:

```sh
CARGO_BUILD_JOBS=2 cargo test -p minik-apps --lib -- --test-threads=1
CARGO_BUILD_JOBS=2 CARGO_PROFILE_DEV_PANIC=unwind cargo build -p minik-apps --lib
rustc --edition 2021 --test tools/arcade-client-host.rs \
  -L dependency=target/debug/deps \
  --extern minik_apps=target/debug/libminik_apps.rlib -o target/arcade-client-host
target/arcade-client-host
```

The standalone harness can also export the production Arcade/Painter output
with the bundled font to an explicit HOST-only directory:

```sh
MINIK_CHESS_HOST_OUTPUT=/absolute/path/to/host-previews \
  target/arcade-client-host render_graphical_chess_host_previews --ignored --nocapture
```

These are real HOST software renders, not Native screenshots or UTM evidence.
The graphical-piece follow-up does not modify or qualify the existing,
immutable prerelease ISO1b; it requires a later integration/build.

Serial library execution avoids contention between unrelated JPEG tests over
their shared decoder. These checks do **not** establish Native rendering,
compositor latency, runtime stack watermarks, guest memory/reclaim or UTM/ISO
qualification. No kernel, profiles, quotas, stack sizes, Store limit or
modern-media defaults are changed.

## Current combined-cut qualification

The combined runtime cut `1155f01482b6c394e4dba6e0b371621211cf6758`
is accepted **only for the scoped normal2/128 MiB core**, not for either
overall combined gate. Both overall failures remain retained. The corrected
second runner exercised the contextual menus, a real paused Video frame,
Office menu undo/redo and native save/reopen with its unsaved-work guard,
actual Preview PDF pixels, Control Center/Focus/Terminal BEL and retained
workspace output. A separate fresh desktop exercised all twelve Music
indices in Playing state alongside the real Apple worker, without Terminal.
This does not prove complete playback of all twelve tracks, gap-free audio,
physical speakers, full Apple fidelity or simultaneous Terminal/Music/Apple.

The three completed diagnostic desktop lifecycles returned to the exact
27391-page and process baselines. That baseline begins **after** real quiet
production autostart and recovery; it is not a cold pre-desktop baseline.
The static ELF frame audit is not a runtime stack watermark or a renewed
native 32-depth qualification. This combined cut has no HiDPI qualification.

The subsequent independent CLI lifecycle failed before Nano displayed its
editor: ANSI size-reply initialization returned `Would block`, and Nano
exited with status1. The reviewed `08bd` parser/deadline correction does
**not** resolve this current Nano GUI failure. Vim and Kilo were not attempted.
The fourth CLI desktop was aborted, without a final reclaim or clean guest
halt claim. Historical editor evidence below does not qualify this cut.

Distribution requires the freshly assembled kernel ISO **plus its separate
current companion**; the ISO is not an autonomous desktop image. The clean
production companion contains exactly64 files:63 assets and quiet
`/data/desktop-startup`, without diagnostic `--trace`, probe, test notes,
the test `hello` document or private media fixtures.

## World photograph backgrounds (source port)

The World unit from `d66c28fcc8e3070d0444a9c34ce72a4d7642d016` is
recontextualized on the current desktop without replacing its in-place content
initialization, Control Center, retained renderer or font/layout fixes.
This port has HOST checks only, not a new Native, UTM, combined-memory or
performance qualification. Historical standalone World results do not qualify
this larger runtime. `tools/world-backgrounds.py` retains that older standalone
fixture's geometry and ELF limit; it is not the current combined-cut runner.

Settings Appearance keeps Aurora, Sunset and Graphite and adds six licensed
photographs: Mount Fuji, the Swiss Alps, Perito Moreno, Selfoss, Grand Canyon
and Lofoten. Install all fourteen files from `apps/assets/world-backgrounds/`
under `/data/world/`, including `NOTICE.md` and `manifest.json`; the twelve JPEG
derivatives/thumbnails total 164924 bytes and are not embedded in the ELF.
Full author, source, license and modification notices and SHA-256 hashes are
preserved. These are actual photographs, not generated landscapes.
The new companion therefore needs fourteen additional files and, if absent,
one `world` directory inode, not the historical exact64-file claim above;
validate its real V5 node/block capacity and unchanged 64MiB disk limit before
assembly.

One 384x240 RGB565 source and a bounded 512-pixel-wide, at-most-480-row
presentation cache are retained. The common 16:10 cache is 512x320; thumbnails
are six 96x60 rasters. Interpolation is not HiDPI source detail or GPU execution.
Known self/ancestor quotas are checked without raising the default512 or
explicit desktop2048 page limits, 64KiB stack or Store 1MiB limit. Allocation
or file errors are reported and retain the prior source and crop.

Motion is opt-in and off by default. Its 120-second active-time cycle zooms
at most 12%, pauses for input, dragging, held buttons, pending damage and
direct video presentation, caps long clock gaps and never queues repaints.
The interval is at least400ms; no JPEG decode or allocation occurs per frame.
An explicit `--wallpaper` still overrides the saved photograph at startup.

Settings opens on the workspace where it is invoked. **Appearance - Workspace
1/2/3/4** selects and saves only that workspace's background; switching by the
workspace controls, keyboard or focusing an app restores the corresponding
choice before the desktop repaint. Theme, accent, footer and photo-motion
preferences remain shared. The nine choices are the three procedural
backgrounds and six photographs above.

`MDP4` is twelve bytes: magic, light, accent, footer/workspace-1 background,
motion, backgrounds for workspaces 2/3/4, newline. Choices0..2 retain the
procedural backgrounds;3..8 select photographs. MDP1/MDP2/MDP3 preferences migrate
their single background to all four workspaces, preserving the existing look;
MDP1/MDP2 decode with motion off. Invalid fields and trailing bytes are rejected
explicitly. Settings stores this in `/data/desktop.prefs`; restarting restores
each saved choice without retaining four decoded photographs in RAM. Only the
active photograph/cache is kept, with unchanged quotas. An explicit
`--wallpaper` is still a global command-line override until a background is
selected in Settings. A failed workspace photo load reports the error and uses
temporary Aurora without overwriting the saved choice.

Selection decodes a candidate before saving and rolls back
on save failure. The old presentation cache may be temporarily released; a
failed cache restoration retains direct-sampled pixels and pauses motion.
Saves remain in-place and flushed, not power-loss-atomic; a partial write may
be rejected on the next launch. No new native memory/reclaim or audio/browser
concurrency guarantee follows from HOST tests.

## Native Control Center

Meta+F3 or the top-right two-toggle button opens the same keyboard/mouse panel.
Arrow keys and Enter activate controls; Escape closes it. The panel fits within
the 1280x800 logical desktop at both native scale1 and 2560x1600 scale2.
The existing UTC clock, Settings, Appearance, desktop widgets and Music actions
remain available.
Controls use the shared 24-window desktop and its stable per-application IDs.
Opening the panel or receiving Terminal attention does not switch the focused
client, replace another application's window, or move it to a different Space.

Focus is Off initially, with Manual and one-hour monotonic-clock options.
It filters **only visual Terminal attention notices produced by actual BEL
output**. It does not mute Music/Video, stop applications, remove terminal output,
or claim to filter Mail/Messages. Fresh BEL output coalesces into one three-second
notice without changing keyboard focus. Focus counts quieted events in fixed
memory; disabling/expiry resumes future notices with one discreet count summary.
OSC title terminators are not alerts, and repainting/scrolling existing terminal
cells does not replay them. An external program explicitly emitting historical
BEL bytes cannot be distinguished from fresh BEL by this byte-stream interface.
Focus state is local to the current desktop instance. The existing fullscreen
mode hides these desktop notices together with the menubar; they are not queued
for replay when leaving fullscreen.

System volume/mute programs the real guest AC97 master, independently of the
stream's Music/Video controls. Buttons and a clickable slider change the normalized
0..1000 level; hardware uses the existing quantized codec attenuation, not linear
software PCM scaling. Master state survives stream close/reopen and remains
kernel-session state when the desktop closes. Setting it requires both
administrator authority and the current root-display lease; an unavailable
device shows its error and disables audio controls rather than claiming success.
The additive AUDIO_CONTROL270 operations6/7 are documented in [media.md](media.md).

Telemetry refreshes once per second using existing native APIs: CPU count and
cumulative user/kernel milliseconds (`U`/`K`, **not utilization percentages**),
free/usable RAM, and RTL8139 IPv4 configuration. The API does not expose link or
Internet reachability, so the panel explicitly says those are unknown/not tested.
There is no guest battery telemetry API: Battery therefore says unavailable,
without fabricated percentages or access to the host Mac's battery.
Telemetry and attention invalidation are separate: an idle one-second refresh
does not dirty the notice area, while notice/Focus expiry still repaints it.
`python3 tools/test-control-center.py` host-tests that sampler contract with
explicit native-API stubs; it is not a guest/framebuffer acceptance test.

`tools/control-center.py --iso PRIVATE_ISO --out STRIPPED_BINARIES
--evidence FRESH_DIRECTORY --scale 1 --cpus 2` exercises actual native PCM master
gain/mute, another PID's stream, permissions, invalid arguments, persistence,
PS/2 UI input, real Terminal BEL, continuing original CC0 Music PCM during Focus,
retained Terminal output/input after a Space round trip, and exact page recovery.
Use the private native 2560x1600 ISO with `--scale 2
--cpus 4`; `--absent` omits AC97 and the network device to check explicit absence.
The runner provisions only its own disks and records original QEMU framebuffer
PPMs, native serial diagnostics, private WAV and artifact hashes. It does not
verify physical host speakers. Coordinate runs: never start multiple guests or
use a running user's VM/disk.
An offline-prepared full-payload `--seed DISK` with a matching `.json` seal skips
the formatter boot and verifies the disk/binary hashes before copying it.
At scale1/2 CPUs, `--music-apple` additionally exercises all twelve original
tracks with the real Apple worker, pause/resume, deadline, cancellation, close
and exact same-boot recovery alongside the controls. It uses two desktop
lifecycles in one guest: Focus/BEL, Music and retained Terminal input/output
first; after exact recovery, a fresh desktop runs Music/Apple with the controls
and no Terminal. Exact recovery is required after each lifecycle.
The retained three-application failure is not an implemented regression fix:
the accepted Music/Apple reservation of 1780 pages plus the largest decoder's
268 exactly fills the unchanged 2048-page self-quota. Terminal's 63000-byte RGB
grid/history adds 16 pages; the observed 1796+268 request fails with `-141`.
This qualification does not claim simultaneous Terminal/Music/Apple support,
and does not raise quotas or remove application functionality.
The option needs the accepted full library and runtime Apple egress; builds
remain offline. Neither an older kernel lacking operations6/7 nor historical
three-slot UI evidence
qualifies as acceptance of this combined desktop.

## Video sources

Video's Open URL button, File menu, Ctrl-L and Meta-L focus a bounded HTTPS
address field. Enter opens; Escape cancels editing/loading. Existing trusted
local-file launches remain supported. Loading uses an owned cancellable task;
HTTPS jobs have a thirty-second whole-request budget. The GUI owns the decoder and actual
audio lease. New submissions retire the previous source rather than leaving
an old clip visible beneath a new URL's error.

Direct supported URLs download completely (1 MiB maximum) before playback;
this is not incremental/live streaming. The default MPEG-1/MP2 player keeps
pause/restart/seek. An optional `modern-media` build also accepts the narrow
complete-file VP9/Opus WebM profile in [media.md](media.md), with reload instead
of seek. Official YouTube URL forms are recognized but currently produce
**YouTube todavia no disponible**, without fetching or substituting a demo.
No Browser/YouTube playable-source resolver is supplied by this UI.

## Bounded browser document profiles

The explicit `--desktop-profile` still requests 2048 process-owned pages after
entry, without changing the kernel quota or 64KiB stacks. Its browser maps
8192 DOM nodes, 6144 CSS rule slots, 1MiB shared document strings, 8192
attribute slots and 512 interactive-link slots; it permits 16 stylesheet requests. These capacities
do not imply support for every admitted selector, script or media format.
Paint commands remain bounded to 2048.
Tab advances the native browser's interactive selection, like Down/j;
Enter activates the selected link, including links beyond the default 64 slots
in the explicit desktop profile.
Inactive DOM/rule/paint/AST slots remain zero-backed demand mappings: compile-time
zero-validity checks protect their types, and admission writes complete records
before advancing the corresponding counters. This avoids charging all unused
profile capacity before the first document.

Document/resource work already runs on an owned background task with cooperative
socket polling; adding another thread does not supply missing web APIs. The
30-second resource-stage budget reserves its final five seconds for completion.
CSS cascade/layout run in a CPU-only scope: their elapsed time does not consume
the resource allowance, so total wall-clock loading can exceed 30 seconds.
Network admission is disabled inside that scope; the existing selector/layout
operation limits, memory quotas and cooperative cancellation remain in force.
This fixes a regression where script downloads exhausted the clock before the
first CSS layout, and a five-second completion could not finish Apple's cascade.
Initial layout and visible images now precede fonts and script resources.
Expired resources can still finish layout from the current DOM and cached assets;
they cannot regain network time. Loading progress reports elapsed wall time
separately from the resource-stage limit.
Rule admission also records conservative tag/id/class and custom-property masks.
They reject only impossible candidates before the existing exact selector and
cascade logic; list alternatives, specificity and media rules are unchanged.
Node masks are recomputed from the current DOM, including after script mutations.
Four conservative selector-list groups retain alternative-specific rejection
instead of collapsing every list to one usually empty intersection. The metadata
costs 40 bytes per admitted rule without raising any capacity or process quota.
A 128-entry, 2560-byte cache additionally memoizes unexpanded custom-property
bindings (including absent ones) only during a single cascade. Exact node/name
checks make collisions misses, and every cascade clears it, so DOM, inline-style
and viewport changes cannot reuse old bindings. Fallbacks and cycle/depth checks
are still evaluated per expression. This avoids repeated ancestor/rule scans.
A font-resource timeout keeps an already valid first paint when its metrics
have not changed; changed metrics require a complete new layout. Successful
completion is labelled `PARTIAL VISUAL: RESOURCE DEADLINE`, retaining the
CSS/JavaScript/font diagnostics and suspending automatic script turns until
reload. If completion fails, the text preview and actual layout error remain.
Cancellation/close/new navigation discard the abandoned generation, including
a cancellation arriving after worker completion but before WM consumption.
An unsuccessful fetch cannot promote a previous interrupted document: completion
also checks the document generation admitted by the current operation.
`tools/test-browser-constructor-host.py` exercises these real Page/Engine/worker
publication decisions with explicit HOST font/network shims; it is not native
Apple rendering evidence and does not add unsupported scripts or font formats.

For the desktop-wait completion API, Browser publishes notifications after its
preview/completion release stores and exposes an absolute guest-millisecond
`wake_deadline(now)`: active jobs refresh progress at 250ms, idle pages at 1s,
and pending VM jobs/events/timers use their actual deadline. The query never
advances the VM clock or runs a callback; due turns still use the owned worker.
It no longer asks `ready_turn()` against a frozen VM clock before admitting a
future timer's first turn. The VM retains its existing checked u32 clock domain:
guest uptime is never truncated into that domain. A pending turn beyond its
range reports the existing arithmetic/clock error once, then avoids a busy loop.
These notification hooks require the desktop completion API; they do not enable
parallel HTTP or relax the resource/cancellation budget.

Normal 512-page launches retain the 512-node, 128-rule, 96KiB-string, 64-link
and eight-stylesheet budgets. Their buffered HTTP responses are now limited
to 96KiB, including stylesheets: larger responses return an explicit HTTP
budget error rather than demand-faulting the browser. A failed navigation
retains the previous page and editable URL. Use the explicit desktop profile
for larger responses; its buffered response ceiling remains 256KiB.
Other HTTP clients using `Client::with_buffers` retain their 256KiB ceiling.
Browser explicitly opts into HTTP/1.x persistence: its exclusively owned Client
retains at most one idle connection, keyed by scheme, hostname and port, only
after a fully consumed Content-Length/chunked/no-body response. EOF framing,
`Connection: close`, redirects with undrained bodies, malformed framing, limits,
cancellation and I/O errors retire it. A failed send/read is reported, never
silently replayed, including on an expired server-side keep-alive connection.
Default clients, explicit API requests and standalone streams still close each
request; only the default-trust GET path can retain a TLS session.
Images release the connection before borrowing TLS scratch without invalidating
their response buffers. Every Browser worker releases idle transport before
publishing completion, including error/cancellation paths: an idle visible
Browser cannot retain the process-exclusive TLS lease needed by another app.
This is sequential connection reuse, not parallel HTTPS: the current TLS bridge
and task-scoped request control still admit one owning task. Resource order,
visible-image priority, memory/receive/deadline limits and verification policy
are unchanged. `tools/test-http-request.py` checks real loopback TCP reuse
(seven mixed-framing requests on one connection versus close-by-default),
origin/client isolation, retirement, cancellation and non-replay; it does not
emulate successful TLS or establish native website latency.
The bridge retains its existing 8192-call/1MiB/60-second transaction ceiling:
the first request includes its handshake. Only a fully consumed pooled response
can admit a new header; only a completely sent new header renews those counters,
retaining that header's actual I/O charges. Partial/failed/cancelled headers do
not renew anything. This does not reset or extend the navigation deadline.
The request-control API can separately reserve at most two explicit worker
permits from an owning scope. Each permit attaches on its own task, shares only
the existing cancellation/deadline/progress control, and retires before its join
completes; the owner retains the scope until every join. Unattached tasks retain
their previous behavior. CPU-only
layout is rejected while worker permits remain admitted, so parallel I/O cannot
gain time through the layout exemption. This admission API alone does not make
the process-global TLS bridge concurrent; Browser still uses sequential fetches.
`probe request-workers` exercises the admission, real task-ID attachment,
CPU-only exclusion, cancellation, retirement and owner-join contract in a
native guest without opening sockets or enabling a second TLS context.
Image admission accounts for resident document/response pages and a runtime
reserve. Explicit cache/mapping failures remain visible in the page status.
Use the desktop profile for large documents together with images.
The visible working set is bounded to 32 compact cache slots and
prioritized by viewport-clipped area, with stable document-order ties.
Fixed-position and legacy-clipped paints use the same visibility as drawing.
This avoids cycling requests through too few slots and starving a later
large photograph. Excess visible images are explicitly diagnosed; neither
the pixel quota nor the process quota is increased.
If memory admits fewer slots, the largest visible images still receive the
available shares instead of rejecting the whole working set.
JPEG/PNG scratch starts at 16KiB and grows geometrically only on a decoder
capacity error, up to the existing scratch ceiling and physical reserve.
Each failed attempt is unmapped before retrying. Small photographs no longer
request a multi-megabyte virtual region merely because those physical pages
are still free; format, source and mapping errors are not silently retried.
`tools/apple-snapshot.py` is an opt-in diagnostic capture of unchanged public
HTML, stylesheets and script responses with the real Minik identity. Its
manifest preserves HTTP errors, original URLs, MIME types, sizes and SHA256
hashes. Captured bytes are not injected into production pages or used as
evidence of native rendering.

Legacy CSS `<!--` and `-->` tokens are ignored between top-level rules,
without stripping quoted declaration values or hiding malformed CSS errors.
HTML text and attributes decode the common Latin/punctuation named references
covered by the bundled atlas, plus valid decimal/hexadecimal Unicode scalars.
The existing bounded reference length, shared string budget and legacy ASCII
callback remain unchanged. Unknown named references and invalid Unicode scalars
remain literal; this is not the complete HTML5 named-reference table.
Decoded characters outside the bundled font coverage still use the diagnosed
bitmap fallback.

Image rasters use a ratio-preserving integer search instead of repeatedly
halving both axes: a 1068x570 box can use 494x264 pixels within the unchanged
128Ki-pixel limit, rather than only 267x143. The visible 32-image working
set shares page-aligned cache capacity by clipped visible area, leaving a
runtime/decoder reserve and crediting reclaimable cached mappings. Total
cache capacity remains 512KiB; failed admission remains an explicit error.
Drawing uses bilinear, alpha-premultiplied sampling, so enlargement is smoother
without dark transparent edges. This does not invent source detail or promise
one stored pixel per display pixel for arbitrarily large photographs.
Cache keys use SHA256 of the resolved source rather than retaining a URL buffer
per entry; the larger entry count uses less mapped metadata than the old eight
URL-bearing entries (3888 bytes/one native page, previously three pages).
Small inline SVGs up to 128x64 physical pixels receive
native-size page shares when available before the remaining capacity is
weighted across photographs. This prevents navigation labels from disappearing
merely because one photograph and seven larger SVGs occupied every slot.
The 512KiB pixel limit, memory admission and explicit errors remain unchanged.

`tools/web-reference.mjs` captures the installed Chrome browser in a separate
temporary profile, at an explicit viewport/DPR, and records font/box/resource
metadata. Its output is labeled reference-only, never Minik output. Optional
`--html`, `--css` and `--css-url` supply unchanged retained public bytes at
their original URLs, with SHA256 recorded; other resources remain live.
DOM readiness, used fonts and visible images are awaited; resource/decode
failures and whether the full load event fired remain in the evidence.
Font-face states, actual CDP platform fonts and successful font resource URLs
distinguish declared CSS families from fonts genuinely used in the reference.
CTA anchors are measured alongside buttons, including computed padding,
white-space, line height and box sizing, so narrow pills can be diagnosed
independently of font differences.
Rejected main documents exit with an error and retain `failure.json`; a
HTTP403/429 screenshot is not a successful website comparison.
For example:

```sh
node tools/web-reference.mjs --url https://www.engineergame.com/ \
  --out build/web-reference/engineergame --width 1056 --height 446
```

`tools/web-compare.py` (Python with Pillow) crops the native scale1 framebuffer
to the same page viewport without rescaling. Supply its native `preview.json`
or frozen-proof result JSON and the reference metadata. It writes a labeled
side-by-side image, amplified absolute RGB differences and descriptive pixel
metrics. It rejects mismatched viewports and unsuccessful reference documents.
Regional metrics also measure viewport-clipped reference rectangles for visible
headings, navigation, images and controls. Reference visibility excludes hidden
display/visibility/opacity and offscreen boxes, not occlusion or overflow clipping.
These are pixel regions, not native DOM geometry or isolated element pixels;
older metadata without explicit visibility retains only whole-viewport metrics.
Live-source differences and resource failures remain explicit; these metrics
are not compatibility percentages or evidence of perfect rendering.
The native runner's optional `--grid-patterns --phase after` checks all six
repeated-pattern rectangles against actual framebuffer pixels, activates a real
link with mouse input, and verifies invalid-pattern diagnostics and recovery.
The existing private native harness accepts `--live-url https://...` to capture
an unchanged page, move the cursor off the page, preserve all rendering errors
in `preview.json`, and verify exact exit reclamation. It uses the supplied
private ISO/disk workflow, never Chrome or rewritten source for native output.
Assertion failures retain a diagnostic screenshot and serial log and still
exit unsuccessfully; a crashed browser is not a successful preview.
Font-enabled builds also require `--decoder-data` pointing to their generated
`target/x86_64-unknown-none/release/build/minik-apps-*/out/brotli-dictionary.bin`.
The harness installs it only on its private disk and records its SHA256.

```sh
python3 tools/web-compare.py --native NATIVE/live-web.png \
  --native-metadata NATIVE/preview.json \
  --reference REFERENCE/reference.png \
  --reference-metadata REFERENCE/reference.json \
  --out build/web-comparison
```

### Translucent backgrounds and rounded boxes

Background colors support `transparent`, RGB/RGBA functional colors with comma
or space/slash alpha, percentage alpha and four/eight-digit hexadecimal colors.
Alpha is clamped and composited against the already painted row; an opaque
cascade override clears the previous alpha. This is background alpha, not
element/group `opacity`, gradients or backdrop filtering.

A single fixed-pixel `border-radius` rounds block, Flex and Grid backgrounds
and borders, and clips decoded image rows. Radii use whole logical pixels and
are clamped to half the box dimensions. Four-corner/elliptical radii and
rounded clipping of arbitrary descendant content remain unsupported.
The existing 64px border limit applies equally to square and rounded borders.
Compositing reuses the row buffer, without allocating another framebuffer.
The automatic-height Flex-column fast path uses the same alpha/radius and
bounded border painter as other layout modes.

The unchanged 512KiB TLS/P256 allocator arena is mapped per operation instead
of occupying the executable's eager BSS. It is initialized only after the
existing profile quota has been selected, preflights the known self and ancestor group quotas,
bounded response storage and 16 runtime pages, and is zeroized then unmapped
after use. Plain HTTP and subsequent image decoding no longer retain these
128 pages. Root certificates, certificate verification, ALPN and TLS protocol
behavior are unchanged; no kernel quota or stack limit is increased.

`tools/css-browser-native.py` includes `/rounded-alpha.html`, checking actual
blue corner, green border, blended red/blue center and rounded PNG pixels.
It retains the unchanged-document render assertion and existing memory limits.

## Photo Booth (source / HOST checks only)

Photo Booth adds an opt-in real-camera preview/photo window and a visible,
separately started macOS camera companion. The companion uses verified TLS on
loopback, an explicitly imported app-scoped CA and ephemeral pairing; it never
activates the Mac microphone. See [setup, privacy, limits and pending guest
gates](photo-booth.md). Source/HOST checks are not a real-camera or UTM claim,
and this app is not part of the frozen `1b12864` release.

## Whiteboard (local-only, HOST-checked source)

Whiteboard is a built-in Minik window available from Applications and F4 search,
not a browser page, Miro integration or online service. It adds sticky notes,
text, rectangles, ovals, directional arrows and freehand strokes. Choose a tool
and drag in the canvas; a click creates a default-sized object. Select picks the
topmost object for moving or Delete. Notes and text accept typing immediately;
Enter edits a selected note/text/shape, Enter adds a line, Backspace erases from
the end and Escape finishes. Editing is append/backspace, not a cursor-based
word processor. Arrow endpoints are geometric, not live object attachments.

Pan drags the canvas. The +/- buttons and PageUp/PageDown zoom between 25% and
200%; Home resets the view. Outside text editing, +/- and 0 also zoom/reset.
Hit testing and painting share the same world/screen transforms. Toolbars and
status remain outside the canvas clip; compact labels fit 320-pixel windows.
Text stays at the desktop's small logical font size while object bounds scale.
Focus, Space, popup and input-loss transitions cancel active gestures. Hidden
windows do not capture input or schedule background repaints.

New/Open/Save are available in the toolbar and File menu. Ctrl-N/O/S and
Meta-N/O/S invoke those same handlers; Ctrl-A or File > Save board as chooses a
different path. The path prompt defaults to `/data/whiteboard.mboard`, typing
replaces its initial value, Enter commits and Escape cancels. Different
`.mboard` paths hold independent boards; parent directories must already exist.
Open validates the complete record before replacing the current board.
New/Open on an unsaved board requires repeating the action to discard, or
Ctrl-S first to retain it. Close and desktop quit similarly retain an unsaved
board on the first attempt; Escape cancels, Save retains it, and repeating
Close/Quit explicitly discards it. Minimize/Space changes keep the live board.

Saves reuse `office_storage` staged writes and flushes, never destination
truncation. New paths use no-replace rename; an existing file must be opened
first. Replacing the opened file verifies its last fingerprint. Write, flush,
format, changed-file, path and capacity errors are visible and keep the live
board. A failure after rename remembers the committed identity for retry; no
stronger power-loss guarantee than the existing VFS helper is claimed.
The versioned `MWBOARD1` binary format stores every object's geometry, text and
stroke points. Reopening resets the viewport, not the document.

Limits are 64 objects, 64 sampled points per stroke, 192 printable ASCII/newline
bytes and eight explicit lines per text object, world origins within +/-30000
and extents/relative stroke coordinates within +/-4096. Stroke/text/object
limits show a notice instead of growing storage. Reads reject files over
64 KiB, unknown versions/kinds, invalid geometry/text, truncation and trailing
bytes without destroying the open board. Models and two bounded I/O buffers
are initialized directly in a lazy mapping (under 192 KiB total), released on
close, not copied through `Content` or placed on its 64 KiB stack. No kernel,
quota, stack, Store limit, modern-media flag or dependency changes are needed.
There is no collaboration, networking, autosave, undo, external-image import or
export service.

HOST coverage: `CARGO_BUILD_JOBS=2 cargo test -p minik-apps --lib whiteboard`
exercises the model, zoom/hit tests, editing, movement, limits and responsive
geometry. `CARGO_BUILD_JOBS=2 python3 tools/test-whiteboard-host.py` compiles the
actual adapter and staged-write helper against explicit host filesystem,
memory and drawing stubs. It checks save/reopen, retained state after corrupt
and oversized input, conflicting files, failed writes/final flush, cleanup and
clip bounds at scale1/2. Those checks are not native syscall, permission,
framebuffer, runtime-stack, performance or combined-memory qualification.
The adapter's pen-pixel regression also checks shallow positive/negative slopes,
reversed endpoints and offscreen segments: scanline spans intersect the finite
segment and cannot extend past its endpoint bounding box.
The same harness compiles both actual WM pointer-dispatch blocks through a
`DerefMut` arena wrapper and checks popup capture routing. Capture predicates
must be read before mutably borrowing the arena's Whiteboard; plain-field
adapter tests alone do not catch that native borrow-checking constraint.
The direct macOS WM check lacks its target-gated native modules/dependencies;
the Minik-cfg HOST type-check additionally requires the existing freestanding
TLS build inputs. No OS/guest execution or native captures accompany this work.

## Application launcher and dock

`/data/minikwm --desktop-profile apps` opens the native application grid. The
current 23-entry `wm::APPS` registry uses five columns.
F1 or Applications in the Minik system menu opens it; arrows select, Enter opens and Escape
dismisses. The bottom dock provides native application shortcuts, with labels
and focused/visible indicators. It retains actual game/mail models and restarts
an exited shell.
Its centered width adapts to smaller displays; narrow slots use compact labels
without allocating a framebuffer cache.
These open the actual frontend, not a store, installer or mock application.

Models are created lazily and use 24 fixed window descriptors, one per App
including Welcome. Each has its own rectangle, hidden state and Space.
One common order drives native and independent-client painting, body/title
hit-testing, focus and keyboard delivery. Switching Spaces preserves this order,
geometry and live client identities; it neither recreates clients nor exposes
another Space's document. Opening an already running app restores its existing
window in that window's Space. F6 and Meta+Tab cycle the common visible window
order instead of toggling one external overlay. Invisible games/video pause.
Built-in close/reopen retains each frontend's existing lifecycle policy;
independent clients negotiate close and keep unsaved-content confirmation.
F10 quits the desktop and releases its single Display lease.
An exited Terminal can be reopened as a new genuine shell. Without activating
the launcher, legacy standalone-client close still exits the desktop.
Mail requires a registered provider client ID and real consent; it never
pretends to have an account. Initialization/resource failures remain visible.

The eight-entry GUI protocol registry has one lazily allocated channel per
entry, including the diagnostic probe; there are no arbitrary extra instances
or stack-resident channel arrays. Failure or BUSY when opening another entry
does not discard a running app. Read credit remains global: at most four reads
and 4096 payload bytes per desktop iteration, shared round-robin rather than
multiplied by the number of clients. Focus/configuration events precede input;
bounded queue backpressure reserves room for a focus change and its input.
Only frames accepted in the current iteration contribute client damage; idle
clients do not repeatedly repaint old regions while another app is typing.
`--trace` reports descriptor/channel sizes, actual live PID/generation,
geometry, Space and common order. The 512/2048-page profiles and 64KiB stacks
are unchanged.

The advanced profile explicitly requests 2048 pages through the existing
per-process API; normal launches retain 512 pages and 64KiB stacks. Large mail
pages initialize in caller storage, not large stack temporaries. Cursor-only
movement repaints the old/new cursor regions. The compositor splits spans at
opaque window boundaries and avoids painting covered clients during drags.

### Recovered cursor and complete registered artwork

The high-contrast cursor restores the existing implementation from
`5e07420bda997e37d4363f2b6370f4c813c02018` and
`693282c909b7e078abaad2b6359365e6c3445006`, rather than introducing another
cursor design. It has a black fill, white antialiased outline and shadow,
18x28 logical damage bounds, scale-one/two rendering and the original hotspot.
The GPU startup probe samples an opaque cursor interior pixel, not its
antialiased tip. This recovery was needed because the historical commits and
their implementation were absent from the composed `2ad6e7d` source.

Calculator restores the artwork from `7a8ee5148dd68743ad9863ec2c682a9a9032e972`.
Office, Messages, Text Editor, Disk Utility, App Monitor and Preview now have
their own vector artwork and material gradients. Both icon matches cover the
complete `App` enum: a newly registered variant cannot silently become another
white question-mark fallback.

`tools/desktop-visual-recovery.py` compares actual before/after QEMU pixels,
using private v5 disks, PS/2 input and a network-disabled empty Browser. It
checks the seven formerly identical fallback icons, distinctive artwork pixels,
cursor contrast on dark/white backgrounds, all four clipped corners, old-cursor
damage removal, real window dragging, keyboard launch and exact free-page
recovery before HALT. Opaque cursor samples prevent a white page from being
mistaken for an arrived pointer. Reproduce each mode with its matching ISO:

```sh
python3 tools/desktop-visual-recovery.py --iso build/visual-recovery.iso \
  --baseline build/visual-recovery-dist/baseline \
  --binary build/visual-recovery-dist/minikwm --cpus 2 --scale 1
python3 tools/desktop-visual-recovery.py --iso build/visual-recovery-hidpi.iso \
  --baseline build/visual-recovery-dist/baseline \
  --binary build/visual-recovery-dist/minikwm --cpus 4 --scale 2
```

Both native runs passed: real 1280x800/2 CPUs and 2560x1600/4 CPUs.
The restored black fill covers 94 versus 38 pixels at scale one, and 375 versus
147 pixels at scale two, on each tested background. The stripped frontend is
1,626,416 bytes, below this proof's 2MiB fixture bound. These are CPU
framebuffer proofs, not a UTM/SPICE or retained-GPU validation; no running user
VM, kernel ABI or process budget was changed.

## Context menus and translucent dock

The menubar starts with the existing Welcome application's Minik M mark, then
the focused application; there is no separate Applications header. Dock, F1,
Meta+A and Applications inside the system menu remain launchers. File, Edit,
View and Window change with the focused app; Help identifies that app and
lists its real shortcuts alongside the desktop shortcuts. F2 opens
menus, Left/Right changes menu, Up/Down selects, Enter executes and Escape
dismisses. File/Edit use the existing Files copy/move/destination, Browser
reload/address, Mail compose and game/video handlers; unsupported editing
actions are not invented. View/Window control actual geometry, focus and
hide/restore. Show Desktop hides windows without destroying their models.
Office File commands send its existing New/Open/Save control bytes through the
live GUI channel; Edit uses its actual undo/redo and internal clipboard in
both Docs and Sheets. Text Editor exposes its implemented Open/Save/Delete
and page navigation, not a fictional clipboard or undo. Notes exposes its
real create/save/search/list handlers. Terminal Edit sends actual Ctrl+C/D
to the existing graphical console, not shell text or simulated output.
Client-owned path inputs and unsaved-work prompts retain the same handling
as the client's own keyboard shortcuts; there is no new capability-reporting
protocol or bypass of those prompts. Read-only/input-mode restrictions remain
the client's responsibility and can produce its existing explicit notices.
Unsupported items are grey and cannot activate by click, Enter or shortcut;
Files/Notes/GUI close-guard modals and Whiteboard path prompts also block app
commands. Browser reload and
page navigation are disabled while editing its address. Minimize works for
registered independent clients as with their existing title-bar button;
zoom/fullscreen remain built-in-only. Menu routing does not change GUI channel
counts, the kernel ABI or resource ceilings; Whiteboard adds its own registry
entry as described above.
The system menu opens Applications/Settings and requires a second explicit
confirmation to quit; cancelling preserves the desktop and unsent work.
F10 remains the legacy direct exit.

`cargo test --offline --locked -p minik-apps --lib wm_menu_tests` exercises the
actual menu against all 23 registered identities, keyboard/pointer disabled
items, contextual labels/help, and real Office New/Open/Save, clipboard and
undo/redo models including the unsaved-work guard. Drawing/Control Center
are explicit host stubs; these checks do not prove GUI transport, disk saves
or framebuffer output. The current combined cut has the scoped normal2
native evidence described above; that does not make either overall gate,
CLI or HiDPI accepted. Historical dock/menu screenshots below are not
evidence for the changed contextual layout.

### Menubar clock and Control Center

The top-right date uses the existing proportional Inter UI face and the same
logical 16px size and baseline as the other menu labels. Its width is measured
with the actual glyph advances: 182 logical pixels cover every supported
weekday/month/day/time combination, with at least 16px to the right edge.
The Control Center hitbox remains 32x32, separated from the date allocation by
12px. Its original two outlined toggle shapes have no permanent background;
only hover and the open state add a subtle highlight. Crossing the hitbox
invalidates the entire control, so cursor-only damage cannot leave stale hover
pixels. Mouse and Meta+F3/arrow/Enter activation retain the existing actions.

The RTC, date formatting, UTC semantics and explicit unavailable/error reporting
are unchanged. No host timezone, fixed display time, external icon asset or new
font dependency is introduced. Normal scale uses the embedded sans face;
HiDPI retains the existing required font atlas and explicit resource errors.
Both native proofs omit optional Browser TTFs.

Actual before/after 1280x800 and 2560x1600 QEMU captures, after acknowledged
complete repaints, verify glyph-atlas pixels, date/control extents, real UTC
conversion, transparent idle pixels, hover restoration, mouse opening,
keyboard activation of Settings, Space switching and HALT. Free pages return
exactly to 27431 and 27430 respectively. Evidence is retained in
`build/menubar-native-*`, including `results.json`, serial logs and
`before/after/01-idle.png`; no kernel, process budget or user VM was changed.

### Desktop keyboard shortcuts

Meta means the **guest** Super/Windows key, not a change to macOS or UTM
keyboard capture. `Meta+F1` opens the real two-page shortcut help; Tab changes
page and Escape dismisses. Its command labels come from the same tables as
dispatch and exclude unavailable built-in window/application actions. Opening
help or menus from built-in fullscreen first restores the window. All existing
menu actions remain reachable through F2, arrows and Enter.

| Shortcut | Existing action |
| --- | --- |
| Meta+1..0 | Files, Settings, Browser, Video, Minesweeper, Tetris, Mail, Terminal, Music, Arcade |
| Meta+A / Meta+F2 / Meta+F3 | Applications / menus / Control Center |
| Meta+Tab | Select the next visible native or independent-client window |
| Meta+H / Meta+Z / Meta+F | Minimize the visible window / built-in zoom-restore / built-in fullscreen-restore |
| Meta+D / Meta+W / Meta+T | Show desktop / toggle widgets / change appearance |
| Meta+Left/Right | Switch between the four existing Spaces |
| Meta+Shift+Left/Right | Move the focused window to the adjacent Space |
| Files: Meta+O / Backspace / R | Open selected / parent folder / refresh |
| Files: Meta+C / X / V | Copy / move / enter paste destination |
| Files: Meta+Delete / G / U / E / P | Confirm move to Trash / open Trash / restore / confirm empty / repair safe metadata |
| Browser: Meta+L / R | Focus address / reload |
| Settings: Meta+L; Mail: Meta+N | Search settings; compose message |
| Music: Meta+P / B / N / R / S | Play-pause / previous / next / repeat / stop |
| Video and Arcade: Meta+P / R; Minesweeper and Tetris: Meta+R | Pause / restart; restart game |
| Office: Meta+N / O / S / Z / Y / X / C / V | New / open / save / undo / redo / cut / copy / paste through its GUI channel |
| Text Editor: Meta+O / S; Notes: Meta+N / S / L | Open / save; new / save / focus list |

Number chords launch the first ten applications; F4 searches the complete
current application registry, including Notes and independent native clients.
The help does not assume the registry contains only ten entries.

Search, launcher, menus, the external registry and Files path-entry/confirmation
retain modal ownership: desktop command chords cannot type into them, launch a
different app or approve destructive work. Space chords also cannot bypass
Files or quit confirmations. External client focus suppresses built-in
application/window commands; F6 cycles the common visible window order and F7
retains the independent-client registry. Ordinary typing, Ctrl chords and right-Alt/AltGr are not new desktop
bindings. Each Meta command owns its repeats and release until key-up; releases
of keys previously delivered to a client still reach that client.
Hidden built-in windows do not retain keyboard-modal ownership.
The external GUI pump validates complete queued replies before checking its
unchanged timeout; a slow desktop repaint must not discard an already completed
client frame. Partial or stalled replies still time out within the existing
bounded read budget.
Browser reload is unavailable during address entry; it cannot append an `r`
to the URL, and the help omits it in that context.
Notes confirmations and independent-client guarded close also retain input
ownership; command/Space chords cannot bypass their dialogs.

`tools/desktop-shortcuts.py --iso FROZEN-2560.iso --host STRIPPED-HOST
--client CALCULATOR --evidence PRIVATE-DIRECTORY --cpus 2|4` checks real guest
PS/2 chords, both help pages, external AltGr input, Files confirmation/modal
ownership, built-in restore/fullscreen, controls, Spaces and native application
input. It provisions only its own disks and requires exact process/page recovery.
This unit does not install anything into UTM, change a VM configuration or
replace an existing VM disk.

Popup presses are captured before underlying window focus/drag; outside-click
dismisses without clicking through. F2 restores a fullscreen client before
opening visible menus. The dock blends its surface with actual underlying
pixels using inexpensive alpha composition, not a blurred framebuffer cache.
`tools/desktop-launcher.py --menus` additionally verifies real menu-triggered
file copy/Mail composition, close/reopen, geometry, dismissal, quit cancellation
and confirmed exit with exact reclamation. It compares actual mouse-opened
Minik popup pixels and the dock's two alpha layers against scanout. A Files
outside-click leaves both real selection rows unchanged; the identical press
with no popup must select the other row, providing a working positive control
instead of relying only on a paused game's unchanged pixels.

The private integrated menu candidate passes these native proofs at 2 and
4 CPUs. `tools/wm-budget.py --cpus 2|4` measures the original default 512-page
quota independently: HTTP uses 422/423/423 owned frames (89 pages remaining);
the isolated disposable-CA TLS build uses 423/424/424 (88 remaining).
The test CA is not added to the production image. These are fixture workloads,
not guarantees that every maximum-capacity document fits. The candidate is
stopped and separate from the previously frozen launcher/UTM pair.

## Real desktop widgets

Applications mode starts on the uncluttered native desktop, retaining unopened
window models without displaying placeholder windows. Its glass cards show
actual UTC RTC time, the current month with correct weekday/leap-year placement
and today's highlight, reported CPUs and actual free/usable physical memory.
There is no weather, battery or Wi-Fi simulation. Missing/invalid RTC or runtime
data has an explicit unavailable state and diagnostic.

Sampling/formatting is cached at one-second intervals; framebuffer blur or
full-screen caches are not allocated. The menu bar shows the same actual UTC
clock, including when the cards are hidden after activation. Background widget painters are skipped
under opaque windows, and periodic card updates do not force a whole Video
window repaint or delay console DSR processing. View's Show/Hide Widgets is a
session toggle. Clicking an exposed card opens the real Settings client.
`tools/desktop-launcher.py --menus --widgets` compares native RTC seconds/date/
weekday/CPU count and real scanout today's-highlight pixels, then exercises
the full desktop lifecycle. The UTC calendar is bounded to the kernel's
validated2000..2099 RTC range.

Opaque window interiors skip shadow overdraw and blank terminal cells skip
glyph rasterization; their background, selection and cursor still paint normally.
This avoids unnecessary CPU work without changing window pixels or adding caches.
The scale-two launcher proof synchronizes repeated navigation keys with actual
guest selection/repaint events, rather than relying on host sleep timings.

The widget increment was verified on two and four CPUs at actual1280x800 and
2560x1600 scanout (scale2 means logical1280x800), including hiding/restoring cards
while retaining the UTC bar, real Files popup positive control and178-alpha Dock.
The explicit desktop profile remains2048 pages; the separate default512 Browser
HTTP fixture measured426/427/427 owned pages (85-page sampled headroom) with an
851512-byte stripped ELF and exact reclamation. These are measured fixtures,
not guarantees for maximal webpages or high-resolution frame rates. The native
Files/Settings proof also checked206 actual Inter32 scanout glyph samples.
The2560 CPU ISO and32MiB standard-VGA profile are explicit prerequisites; this
does not claim deployment in the user's UTM VM or Mac-native GPU acceleration.

## Safe native Trash

Files has a real Trash sidebar and File-menu actions. `T` asks to move the
selected item, `G` opens Trash, `U` restores without overwriting, `E` asks before
emptying all Trash, and `H` repairs demonstrably safe pending metadata. Escape
cancels either destructive confirmation. The legacy Delete key remains a
separate permanent-delete confirmation; inside Trash it also retires the journal.
Rows cache original names, not filesystem reads during painting.

This increment requires the additive atomic `rename_no_replace` syscall272
(kernel dependency `b8197fd67a4ef5048f20624412aa529bfbf05be1`).
Persistent operations require writable MinikFSv4. A non-mutating self-rename
checks capability before creating anything, so missing ABI, v2/v3/v5, read-only,
cross-mount and permission failures remain explicit; there is no copy or racy
stat-plus-rename fallback. Ordinary Files moves now use the same atomic operation.
The first frozen desktop/UTM bundle has not been modified.

Private700 directories `/data/.minik-trash/files` and `/data/.minik-trash/info`
hold uniquely named payloads and600 metadata. A bounded ASCII `MTR1 NODE ORIGINAL`
record is created exclusively and flushed before moving the inode. Restore uses
atomic non-replacement and flushes before retiring metadata. Journal plus rename
are not one transaction: failed/interrupted operations may leave pending records.
Recovery removes only records whose absent payload and original inode prove that
data is still safe; missing/changed data, malformed metadata and unknown payloads
are preserved with errors, never guessed or automatically deleted.

Confirmed emptying validates all payload metadata and walks trees before deleting
anything. It is bounded to64 entries,256 nodes and16 descendant levels; oversized
trees remain restorable. Actual deletion is sequential, not an atomic all-or-none
empty: concurrent mutation or I/O failure can leave a partial empty and an explicit
error. Reserved Trash locations cannot be clipboard-moved or overwritten.

`tools/desktop-apps.py --trash` verifies actual PS/2 cancellation/sidebar/restore,
cold-boot inode persistence, collision preservation of both nodes and byte contents,
safe and ambiguous journal stages using native writes, unknown-payload protection,
recursive confirmed empty, a depth17 preflight preserving data and successful restore,
and exact resource reclamation on two and four CPUs. The original fixture is
preserved. These reconstructed journal stages do not claim exhaustive power-loss
coverage of the application; the kernel owner separately proved the rename transaction.

Final native2/4 runs also pass the complete launcher at1280 and true2560/scale2,
and the actual HiDPI Trash/Files/Settings flow including206 Inter32 glyph samples.
`--trash-unavailable v5|readonly` verifies explicit errors and byte-identical disks.
`tools/desktop-launcher.py --menus --widgets --trash` additionally exercises
cancel/move/restore inside the complete nine-shortcut desktop, captures real Trash
with the shared host, and verifies the restored source inode and bytes after exit.
It rejects destructive keys after Show Desktop and explicitly reopens Files
through the real Dock before requiring visible Trash row pixels.
`tools/desktop-coldboot.py --scale 2` verifies the stopped startup pair across
two real cold boots with explicit32MiB VGA, actual2560 scanout/logical1280
and shell recovery; its default remains1280/scale1. Source disks are never modified.
The859704-byte stripped ELF's separate default512 HTTP fixture owns428/429/429
pages (83-page sampled headroom) and returns the exact baseline. The combined
test-CA TLS ELF is863800 bytes and owns429/430/430 pages (82-page headroom)
on2/4 CPUs, also returning the exact baseline; production trust is unchanged.
These are measured fixture workloads, not maximum-document guarantees. Legacy native
Video still presents199/200 frames in8000ms on2/4 (24.875fps), with measured
maximum lateness54ms on each, exact frame/cursor/drag/seek pixels and cleanup. Those
video figures are not a widgets-enabled or high-resolution frame-rate claim.

## Native Video window

`/data/minikwm --desktop-profile video /data/earth.mpg` opens real bounded
MPEG-1 video in the shared desktop. `--video-file PATH` selects the launcher's
lazy Video source; `--loop` restarts natively at EOF, without injected host keys.
Space/P pauses/resumes, R restarts, arrows seek and the progress bar seeks.
Frames preserve aspect ratio and show known native duration; errors are visible.
Distribute `apps/media/NOTICE` with the binary, for example as
`/data/PL-MPEG-NOTICE`. Audio is unsupported in this frontend revision.
The separately tested browser DOM/media bridge is not a shipping-browser claim.

Playing frames update only the picture and periodic controls, not all window
decorations. Per-cycle diagnostics separate decode, scale/span submission,
composition, presentation and input-poll intervals. CPU framebuffer upload can
still limit large video/drag responsiveness; this is not a 60FPS or physical-GPU
claim, and increasing RAM is not a substitute for measuring that cost.

`tools/desktop-launcher.py` verifies native grid/dock input, every frontend,
actual file copy/Settings persistence/HTTP/video pixels/gameplay/shell,
state retention, terminal restart and exact reclamation, then creates a new
stopped image with `/data/desktop-startup`. Run it on private disks with
`--cpus 2` and `--cpus 4`; a startup-aware init is required to auto-run that file.
Shell input uses the graphical-terminal proof's paced PS/2 keys and requires
exact native output glyphs at either scale, not an uninterrupted mirrored
serial line: repaint/widget diagnostics can interleave with that trace.

## Native game widgets

`minik_apps::graphical_games::{MinesWidget,TetrisWidget}` provide allocation-free
graphical clients for the existing game rules. Minesweeper shares its exact
9x9, ten-mine, safe-first-reveal, flag and bounded flood-fill model with the
`mines` terminal command; Tetris reuses the existing collision/rotation/line-clear
model without changing the CLI command. Art is original geometric tiles and
blocks, with no proprietary assets or music.

The desktop host supplies `Painter::fill(Rect,color)` and
`Painter::text(x,y,text,color,size)` with clipping and the native fonts.
Construct with `new(monotonic_ms)`, call `tick(now_ms)` for timed updates,
`key(GameKey,now_ms)` for keyboard actions, and
`pointer(content_rect,x,y,pressed_buttons,now_ms)` for actual PS/2 press edges.
Coordinates are logical absolute screen coordinates. The host owns the
exclusive display lease, focus, minimize/close and repaint lifecycle.
Widgets own no display or OS resource and retain no draw-command arrays.

Mines uses left click/Enter to reveal, right click/F to flag, and arrows to
select. Tetris uses arrows to move/rotate/soft-drop and Space to hard-drop.
Both provide clickable Restart/Pause and R/P keys. Mines time starts on the
first unflagged reveal, freezes during pause and at win/loss, and resets on
restart. Tetris gravity accelerates as lines accumulate, uses bounded catch-up,
and does not burst after pause. Small client areas explicitly request a larger
window instead of drawing an unplayable clipped board.

MinikWM is an opt-in, disk-only static Rust ELF using the native Minik ABI,
not Linux, X11, a browser or an embedded RAMFS program. The kernel obtains the
actual framebuffer from Limine. User space paints CPU-rendered RGB scanline
spans, bounded independent windows, title bars, shadows and a software pointer.
Click focuses/raises a window; hold the left mouse button on its title bar
to drag it. Tab cycles focus, physical arrow keys move the focused window
by 12 pixels outside fullscreen, and physical Escape exits to the **serial** shell.

The bounded window pool retains Settings, Files, Welcome and each opened
frontend independently, alongside the live GUI protocol clients. App identities,
focus, dragging, minimize, restore, Spaces and fullscreen share `wm::Desktop`;
these are not screenshot windows. Files and Settings work in
browser/terminal/game sessions too.
F6 cycles focus and F10 closes the desktop in every mode.

The optional `term` mode below adds a genuine graphical shell and native nano.
There is **no POSIX PTY, GUI application protocol,
USB input, full Unicode shaping/font fallback, system-wide clipboard,
arbitrary live terminal resizing or display-mode switching**. No signed package artifacts or
publisher keys are modified, and this executable is not in the existing signed
package catalog. Files and saved preferences require mounted `/data`; the initial desktop
requires an actual mode of at least 1024x768 and at most 16384 in either dimension.
An unsupported mode reports its real dimensions and fails, rather than inventing
or silently clipping the physical display. The last framebuffer remains visible
after exit/fault: the original console is serial, not a framebuffer console.

## Native visual redesign

The desktop now uses an original native gradient background, rounded
charcoal windows, layered software shadows, a restrained read-only top bar,
original geometric dock icons and real grayscale fonts. UI labels use
proportional Inter 16px; terminal cells use DejaVu Sans Mono 16px at 10x20
pitch. Coverage is packed to 4 bits (16 grayscale levels) to bound resident
memory. These are independently rasterized font outlines, not scaled 5x7
diagnostic glyphs. Assets, copyright, licenses, source hashes and the offline
converter are documented in [the native asset notice](../apps/assets/NOTICE.md).

Outside launcher mode, the red control closes the whole desktop for the third window (including
native shell cleanup); on Settings/Files it hides that client. Yellow
minimizes a window; its dock icon restores and focuses it. Green maximizes to
the desktop work area and restores the previous rectangle. F11 independently
toggles the focused window to the **full display**, hiding the menu/dock,
then restores the prior rectangle. This is not a display-mode change.
Title dragging remains real PS/2 input. The terminal stays an actual 80x24
grid in larger/maximized windows: there is no claimed dynamic terminal resize.
The dock never launches fake apps. Application menus and real widgets are
functional as described above, including the separately kernel-gated Trash.

At 1280x800 the terminal starts at (144,124), size 832x548; its first cell is at
(160,172). Browser chrome starts at (100,96), size 1080x600. Titles are 40px.
This layer preserves the own native HTTP(S)/HTML/CSS/bounded-JavaScript engine.
Browser chrome uses Inter and a rounded editable URL bar with working Back and
Reload buttons; page text remains measured monospace. The page rectangle stays
at title +76, with height `window.h-154`, for layout, painting and click testing.
It is not Chromium, WebKit or Firefox and does not claim their standards coverage.

`Row::rect` and `Row::small_text` retain their callable contracts.
`Row::sized_text(x,y,text,color,size)` uses shared
`minik_apps::ui::text_advance(size)` and `text_height(size)` metrics.
Requested sizes quantize to 8/12/16/24/32px through `font_size`; default 16px
is 10px advance/20px height. `Row::ui_text` draws proportional Inter 16px,
with `ui_advance(byte)` reporting the actual advance. Printable ASCII only;
other bytes become `?`. Browser layout must use the same measured size as paint.

Optional `/data/minikwm --wallpaper /data/photo.mwp` loads a real bounded
RGB565 file from the native filesystem; legacy MWP1 photos and row-RLE MWP2
artwork are supported. `term` or `browser`
may accompany it. Missing paths, wrong formats, oversized or truncated files
fail visibly. The default gradient needs no disk asset; explicit missing/invalid assets do
not silently fall back. Font/image assets are deliberately bounded to
preserve the existing 512-owned-page budget **including TLS BSS and browser
allocations**. No kernel/ABI/quota change is needed. Software composition is
not GPU acceleration, true blur, or a guaranteed 60FPS compositor.

Final UI-layer proof uses cached Docker `--pull=never --network none`,
`CARGO_BUILD_JOBS=2`, private `build/polish.iso` and exclusively private disks.
Run each command with `--cpus 2` and `--cpus 4` inside that image:

```sh
make -j2 optional-apps
CARGO_TARGET_X86_64_UNKNOWN_NONE_RUSTFLAGS="-C link-arg=-Tuser/linker.ld -C relocation-model=static -C code-model=small -C no-redzone=yes" \
  cargo build --offline --release --target x86_64-unknown-none -p minik-apps --examples
python3 tools/minikwm.py --iso build/polish.iso --out target/x86_64-unknown-none/release --evidence build/polish-evidence --cpus 2
python3 tools/graphical-terminal.py --iso build/polish.iso --out target/x86_64-unknown-none/release --evidence build/polish-evidence --cpus 2
python3 tools/native-browser-polish.py --iso build/polish.iso --out target/x86_64-unknown-none/release --evidence build/polish-evidence --cpus 2
```

Supply the terminal harness's `--nano` and `--vim` options with existing genuine
native artifacts to verify edit/save and exact 10x20 coverage, including the
cursor underline. The test also compares the same real 80x24 output in F11
fullscreen and restored windows. There is no editor-download dependency.
Desktop proof checks 22 actual photographic pixels, round corners, focus/drag,
working controls/dock, F11 completed repaint and exact geometry restoration,
valid disk wallpaper and explicit invalid-format/missing-argument/truncation/
oversize errors, with full recovery after each.

`--trace` reports aggregate owned frames through syscall 195 **and per-process
owned frames through syscall 193**. These measure resident ownership, not unused
virtual reservations: lazy browser arenas also consume the process reservation
quota. The VM trace reports the actual self limit and explicit user reservations
separately; the latter does not include ELF mappings.

Music reads an opened file's bounded `fstat` size directly into its decoder-owned
mapping, with a 16-byte-aligned decoder arena and page-rounded input/arena/PCM
storage. It no longer reserves a temporary 1 MiB input plus a second full-size
decoder input. The existing 1 MiB/18,000-frame music limits and short-video
profile remain unchanged. Premature EOF, file growth, invalid MP2 and decoder or
allocation failures close the descriptor and release the owned mapping rather
than reporting playback success. This keeps Music and the browser within the
existing desktop quota; it does not reserve headroom for arbitrarily many apps.
`tools/wm-budget.py` launches the WM on a private background job and queries
its exact PID through native `top`, comparing ready/home/link stages with the
same actual HTTP or TLS workload. The following numbers are historical, not
the combined-client budget: at base `2b1947b` the browser owns 351 pages;
the visual redesign owns 409, a **58-page increment**, leaving 103/512.
The terminal owns 301 pages. Atlas storage totals 96,045 bytes; embedded photo
storage is 128,008 bytes. A maximal disk override adds 32 owned pages.

TLS budget/proof uses a separate `target/polish-tls` test-only binary with the
**complete production root store plus** a disposable fixture CA, not a smaller
replacement trust store. The original ISO and production binary stay unchanged.
Build with `MINIK_TLS_TEST_CA` pointing at that concatenated PEM and the original
freestanding linker flags; run `native-browser-polish.py --tls` against that
output. The TLS arena is fixed, already resident in ELF BSS; sampled own frames
remain 409 at ready and after both actual TLS fetches (same 351-to-409 base delta).
This evidence is not a claim about transient socket/kernel memory or an unlimited
future browser-engine budget. Combining another engine must remeasure its own
quota, especially before enabling the additional disk override.

Ordinary HTTP GET and streaming requests retain a 1536-byte request-header
buffer on the native 64-KiB stack. Authenticated API requests use their separate
8192-byte specialization, preserving the existing bearer/header limits.
Using the API-sized buffer for browser navigation exhausted the stack under
the synchronous link-activation call chain; the native browser proof covers
that path without increasing the stack or process quota.

Each proof exclusively provisions new `build/gpu/native-*/blank.img` and
`proof.img`, strips probe/WM copies, stops every guest in `finally`, and writes
`format.log`, `serial.log`, `evidence.json`. No default/live disk, viewer,
publisher key or sibling fixture is used. Focused encoder tests:

```sh
rustc --edition 2021 --test kernel/src/gpu_protocol.rs -o /tmp/gpu-protocol
/tmp/gpu-protocol
```

Measured states must be kept distinct:

| State | Evidence |
|---|---|
| Virtual 2D transport | Native PCI negotiation/queue replies, explicit no-VirGL error, CPU fallback and exact free-page baselines |
| Real 3D execution, software host | Native shader draws, scaled red quad, blue clear, `7f8000` alpha overlap, real `TRANSFER_FROM_HOST_3D` readback; not a generated image |
| Native 2560x1600 scanout | Explicit GPU mode, actual far-corner readback `(2559,1599)`, WM desktop/window/pointer readback and reported physical dimensions |
| Lifecycle/CPU recovery | Normal/fault/exit/kill/identity/jail cleanup and unchanged free pages; real QMP CPU framebuffer pixels after GPU close |
| Ownership/FPU preservation | Another root process is denied every leased operation; stale handles remain invalid after reopen; existing native FPU isolation probe passes after GPU teardown |
| Native Mac renderer | Private signed UTM 5.0.9-2 / QEMU 10.0.12 reports `ANGLE Metal Renderer: Apple M5 Max`; native shader/alpha/2560x1600 resource readback passes |
| End-to-end GPU display | **Unverified**. The user reported inactive UTM output; active-GL QMP dumps are entirely black CPU shadow surfaces, not valid GPU frame captures |

Final software-host evidence is retained in `build/gpu/native-cdyyapzv` (CPU2)
and `build/gpu/native-kajeogn3` (CPU4). Both contain actual 2560x1600 pixel
readback, ownership/FPU/lifecycle results and CPU-restoration captures. The
2D-only fallback is in `build/gpu/native-o9a8xauk`; unchanged CPU focus/drag
regression evidence is in `build/gpu/cpu-final/native-foiqsjna`.

QEMU 7.2 GTK GL exposes no CPU surface for QMP `screendump` while 3D is active.
That limitation is recorded, not replaced with a mock screenshot. Actual
compositor pixels are read back through the native GPU protocol. CPU screenshots
after reset are real QMP captures. No measured performance/FPS improvement or
physical-host acceleration is claimed from this llvmpipe proof.

### Native UTM runtime and usable CPU fallback

The normal signed main app successfully launched the new private
`build/gpu/MinikGpuNative-de977eb3.utm` package. Direct helper invocation was not
used: it requires the app's inherited sandbox. No app signature, entitlements,
global security settings or user VM was changed. `utmctl` AppleEvents were denied
with OSStatus `-1743`; that permission was not bypassed or modified.

An initial serial `WaitForConnection=true` blocked QEMU before SPICE startup.
A second start then failed because the first experiment already owned port
49182. Only the UUID-verified experiment was stopped. Serial wait is now false;
normal startup was verified **before** any serial client connected.

Native GL logs identify OpenGL ES 3.0 / ANGLE Metal on Apple M5 Max. Real GPU
shader, alpha and 2560x1600 far-corner readback passed, and SPICE logged GL
scanout/draw delivery. Nevertheless, the user's inactive-output report was not
resolved by those facts. Both 2560x1600 QMP dumps contained exactly 12,288,000
zero RGB bytes and were rejected. Neither a working GPU desktop nor improved
performance is claimed from that capture.

For a usable display, the **same** experimental UUID
`D7AA7735-C099-4B63-BA2D-6EA51DCFB3E4` now uses standard VGA, 128 MiB / CPU2,
and is labeled `MinikGpuNative-de977eb3 (CPU fallback)`. It uses new copies of a
separately verified native multimedia ISO/disk, not new multimedia code in this
GPU commit. `/data/mediaprobe /data/clip.mpg --loop` plays a small native MPEG
test pattern without audio. Actual 1280x800 CPU frames differ by 37,722 RGB
bytes over one second; native PS/2 Space freezes the frame and resumes motion.
The SPICE display, input and cursor channels are connected. This is explicitly
CPU-only video, not GPU decoding.

Runtime evidence remains in that package: `native-metal-debug.log`,
`native-serial.log`, `native-evidence.json`, `startup-no-serial-client.json`,
`cpu-visible-evidence.json`, `cpu-visible-serial.log`, and `cpu-video-01.png` /
`cpu-video-02.png`. The current private serial/QMP listeners are loopback-only
49212/49213. The original GPU ISO/disk and all software-host proofs are retained;
no source multimedia disk or live Docker/VNC copy was altered.

### Opt-in desktop autoboot and native input

PID 1 optionally reads `/data/desktop-startup` once per boot. The whole file
must fit in 256 bytes, including a trailing newline; it must contain one
nonempty UTF-8 command with an absolute executable path. Existing bounded
argument parsing and `SPAWN_VECTOR` handle quoting. This is not a shell script:
there is no command substitution, pipeline, or interpreter added to init.
No file means the original `/bin/sh` startup/restart loop. Invalid/read/spawn/
wait errors are explicitly reported; exiting the startup app also returns to
the console shell, rather than creating an automatic desktop restart loop.
Remove the file from that recovery shell to disable autostart on the next boot.
No process quota or kernel resource limit is changed.

For the separately installed modern desktop/video binary, the private demo
file contains:

```text
/data/minikwm --desktop-profile --loop --media-credit NASA-12x video /data/earth-fast.mpg
```

`--desktop-profile` is that app's explicit 2048-page self-quota opt-in, not a
change to the normal 512-page process default. Its decoder and scanout remain
CPU-only, with audio unsupported; GPU resource readback is not GPU video
decoding or a verified GPU GUI.

The focused guest test is `tools/startup.py --iso PRIVATE.iso --source
STOPPED-v4.img --source-stopped --evidence PRIVATE-DIRECTORY`. It tests absent
configuration, a quoted executable, oversized/malformed/multiline/non-UTF-8
input, empty commands, relative paths and missing executables, with a real
interactive recovery shell in every case.
`tools/desktop-coldboot.py --iso PRIVATE.iso --source STOPPED-DESKTOP.img
--source-stopped --command 'EXACT STARTUP COMMAND' --cpus 2
--evidence PRIVATE-DIRECTORY` copies the stopped source and cold-boots that
same private copy twice. It checks the exact init command, real 1280x800
framebuffer capture, F10 shell recovery, retained startup file and equal free
pages after both exits; repeat with `--cpus 4`. The source hash must stay
unchanged. This startup proof does not replace application-click or video
performance proofs.

Two additional private 2-CPU/128-MiB boots automatically displayed the installed
1280x800 Video desktop without a serial launch command. Actual CPU frames
changed 672,597 and 674,709 RGB bytes over 0.7 seconds; relative PS/2 moved the
cursor from (640,400) to (720,424), and F10 returned to the recovery shell.
Artifacts are under `build/gpu/startup-proof/startup-h2z4c4zf` and
`build/gpu/desktop-autoboot-bpe9m6j8`. These are software-QEMU boot/input proofs,
not a claim of smooth native-Mac playback or physical GPU presentation.

The new `MinikDesktopDirect-de977eb3.utm` package, UUID
`C309D1F3-AE2D-4773-A732-0E765A97F8DE`, received this proved pair only while
stopped. Its former files are retained as `Data/desktop-before-autoboot.iso`
and `.img`; the older D7AA7735 experiment was not changed. Native UTM's saved
`screenshot.png` after deployment shows the real Video desktop at 5440/8000ms
and the new 90-byte startup file in Files. This is a recorded native frame,
not current live-state evidence: helper 15041 subsequently exited and its ports
disappeared. The user subsequently confirmed "La he detenido yo": this was
an intentional Stop, not evidence of a host crash. The stopped state is
preserved while playback/input improvements are prepared. No automatic
relaunch, RAM increase, or security setting change was made.
This package's loopback serial port is
49312; 49313 is a standard **HMP** monitor, not QMP.

UTM's native view must capture input for this PS/2-only guest. Its default
capture/release shortcut is **Control+Option**; the alternate/VoiceOver setting
uses Command+Option. The toolbar's Capture Input action is another option.
The official `VMMetalView.swift` sends relative motion only when captured;
uncaptured motion is absolute. No global UTM setting or macOS permission is
changed. A guest-injected PS/2 test does not establish real host mouse capture.

### Published wire definitions and notices

Definitions were verified against [Linux v6.12 `virtio_gpu.h`](https://github.com/torvalds/linux/blob/v6.12/include/uapi/linux/virtio_gpu.h)
and [UTM virglrenderer revision `9fbc538ac6441fb305d5963e09c70890fec0216b`](https://github.com/utmapp/virglrenderer/tree/9fbc538ac6441fb305d5963e09c70890fec0216b)
(`virgl_protocol.h`, `virgl_hw.h`, `gallium/include/pipe/p_defines.h`).
Kernel encoder/shaders are authored here, not a Mesa/renderer implementation port.

VirtIO definitions: Copyright Red Hat, Inc. 2013-2014. Authors Dave Airlie and
Gerd Hoffmann. Redistribution and use in source and binary forms, with or
without modification, are permitted provided that source redistributions retain
this copyright notice, conditions and disclaimer; binary redistributions
reproduce them in documentation/materials; and neither the name of IBM nor
contributors' names endorse/promote derived products without prior written
permission. THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
"AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO,
THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE
ARE DISCLAIMED. IN NO EVENT SHALL IBM OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT,
INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING,
BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF
LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE
OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED
OF THE POSSIBILITY OF SUCH DAMAGE.

VirGL definitions: Copyright 2014, 2015 Red Hat. Gallium definitions:
Copyright 2007 VMware, Inc. All Rights Reserved. Permission is hereby granted,
free of charge, to any person obtaining a copy of this software and associated
documentation files (the "Software"), to deal in the Software without
restriction, including without limitation the rights to use, copy, modify,
merge, publish, distribute, sublicense, and/or sell copies of the Software,
and to permit persons to whom the Software is furnished to do so, subject to
the following conditions: The above copyright notice and this permission
notice shall be included in all copies or substantial portions of the Software.
THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NON-INFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS OR THEIR SUPPLIERS BE LIABLE FOR ANY CLAIM,
DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE,
ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER
DEALINGS IN THE SOFTWARE.

## Measured CPU span staging

`DISPLAY_SPAN` now stages user pixels page-by-page, after the **same complete
`UserSpace::prepare` range/permission/demand-page transaction**. Each source
page is translated independently; physically adjacent pages are not assumed.
The kernel gate prevents remapping during the copy. Only this syscall's pixel
copy uses `read_pages`; general user reads/writes and the span header reader
are unchanged. The existing 4096-byte staging buffer, span validation,
kernel-only framebuffer and per-pixel volatile stores are unchanged. There
are no new ABI operations, allocations, quotas, or alpha semantics.

The original pixel-loop assembly already hoisted format shifts, pitch and
destination row. The demonstrated bottleneck reduction instead removes a
four-level page-table walk **for every input byte**. A separately measured
common-RGB mask variant produced no demonstrated additional gain and was
removed; other formats retain the original conversion.

Identical quiet, sequential software-QEMU runs used the same native
`mediaprobe`, both 320x180/200-frame/25-fps/8-second clips, 128 MiB, and scale4
presentation at 1280x720. Times are fenced guest TSC intervals calibrated to
guest monotonic time, including preemption, not physical CPU cycles.

| CPUs / clip | Presented frames, before -> after | Mean display ms/frame, before -> after | Maximum display ms, before -> after |
|---|---|---|---|
| 2 / earth | 46 -> 118 | 157.30 -> 52.53 | 165 -> 61 |
| 2 / fast | 45 -> 121 | 158.01 -> 52.85 | 174 -> 56 |
| 4 / earth | 45 -> 117 | 157.94 -> 52.77 | 170 -> 58 |
| 4 / fast | 45 -> 117 | 159.76 -> 52.45 | 175 -> 54 |

This is about 3x lower mean presentation time, **not full 25-fps scale4 playback**
or a native-Mac/GPU performance claim. Normalize by presented frames: total
span time alone is misleading when the improved kernel presents more frames.
Aggregate owned-page phases remain 251 -> 375 -> 529 -> 251, and each process
returns to its exact free-page baseline. Normal limits remain 512 owned pages
per process, 64-KiB user stacks, 16 processes and 32 tasks.

Artifacts: `build/gpu/span-baseline-{2,4}/proof.json`,
`span-copy-{2,4}/proof.json`, and rejected-mask `span-fast-{2,4}/proof.json`.
The independent media unit's `tools/media-profile.py` reproduces these paired
runs with the same binary/clips and distinct private evidence directories.
The final page-copy-only image is `build/gpu/span-final.iso`.

`tools/minikwm.py` additionally verifies exact real RGB/ignored-alpha pixels
across physically noncontiguous readonly pages, demand-zero reads, an invalid
next page without partial framebuffer changes, and the user-address upper
bound. Existing root/jail denial, lease/fault/kill/identity cleanup, native
CPU cursor/window movement, reacquisition, IRQ and x87/SSE2 isolation checks
also pass on 2 and 4 CPUs. Artifacts:
`build/gpu/span-validation-2/native-t7u8kscn` and
`build/gpu/span-validation-4/native-fgtyeva7`.
No source disk, existing UTM guest or global host setting was changed.

## Existing RTC clock API

For subsequent real clock/calendar widgets, the existing `UNIX_TIME` syscall
64 is exposed as typed `minik_user::unix_time() -> Result<u64>`, returning Unix
epoch seconds. It does not reserve another syscall after audio 267..271.
The kernel already validates two matching bounded CMOS snapshots, update
state, battery validity, BCD/binary and 12/24-hour encoding, complete leap-year
dates and the supported 2000..2099 century. Invalid/unavailable RTC data
returns `UNAVAILABLE`; show that state rather than inventing a date.
QEMU `-rtc base=utc` and native UTM `RTCLocalTime=false` give UTC, not a guessed
Mac local timezone. This additive user API does not alter the frozen first
all-app bundle or imply weather, battery or host Wi-Fi APIs.

## Functional Files and Settings

Launch `/data/minikwm files` or `/data/minikwm settings` to focus that client.
Files lists actual directory entries in bounded 12-entry pages, with type and
native size, keyboard selection and clickable locations. `/` starts absolute
path entry; Enter opens the selected directory or a read-only first-1024-byte
ASCII preview; Backspace goes to the parent; PageUp/PageDown change listing pages.
Control/binary preview bytes are visibly replaced, not interpreted.

C/Ctrl-C copies the selected path into the app clipboard; X/Ctrl-X selects a
move. V/Ctrl-V requests an absolute destination, then Enter performs the native
operation. Copy streams in 4096-byte chunks and rejects an existing destination;
directory copy is explicitly unsupported. Move uses same-filesystem native
rename, rejects an already existing destination before calling it, and has no
concurrent-writer exclusion guarantee. Delete requests permanent removal;
Enter confirms and Escape cancels. Errors remain visible; a failed copy may
leave a partial **new** destination. Copy/move/delete flush the native storage.
There is no Trash, recursive delete or transactional file operation claim.

Settings has a searchable original sidebar, selected General category and
rounded grouped cards. General/Displays/Network/Storage show actual native mode,
memory, mounted/read-only filesystem state and available Ethernet IPv4 state.
Wi-Fi has no native scanning/connection driver; Bluetooth, cloud accounts and
update service are explicitly unsupported, not fake enabled toggles.
Enter refreshes actual state. Appearance changes light/dark client surfaces,
accent color and the visible desktop status bar. Those real preferences persist
in the validated 8-byte `/data/desktop.prefs` record, with native flush. Saves are
in-place, not power-failure transactions; a failure restores the previous UI
and reports the error.

## Physical HiDPI and optional GPU

`--scale 2` means real logical1280x800/physical2560x1600 rendering, not a viewer
zoom. Text uses newly rasterized Inter32 and monospace16/24/32/48/64 outlines,
not stretched lower-resolution font bitmaps. Layout and input stay logical;
physical mouse subpixel remainders survive between events. CPU scanline uploads
are at most960pixels. The bounded `Content` arena is process-owned rather than
returned by value, preserving the existing64KiB stack.

Install `apps/assets/mono-large.bin` at `/data/mono-large.bin` and
`apps/assets/inter-gray-32.bin` at `/data/inter-gray-32.bin`, and optionally
`apps/assets/dusk-2560.mwp` at `/data/dusk.mwp` on a **private stopped** data disk.
The latter is original procedural landscape artwork, not a photograph upgrade.
Its row-indexed RGB565 runs decode one scanline at a time. The old NASA photo
remains an independently credited optional MWP1 override, not the default.

```sh
/data/minikwm --scale 2 --desktop-profile --wallpaper /data/dusk.mwp settings
/data/minikwm --gpu --scale 2 --desktop-profile --wallpaper /data/dusk.mwp files
```

The explicit `--desktop-profile` asks the existing per-process VM-limit API for
2048pages before loading optional disk font/image resources; default launches
retain512pages. No global/kernel quota or stack limit changes. Font resources
are230850 and76000bytes; the2560x1600 compressed landscape is85836bytes. These disk-only
assets remain below both legacy2MiB file and1MiB signed-artifact limits; they are
not added to the signed package catalog. MWP2 accepts at most2560x1600 and1MiB,
validates exact row lengths/offsets/runs/trailing data, and never allocates a
full-screen image. No MinikFSv5 requirement is introduced.

CPU mode requires an actual sufficiently large Limine framebuffer. A private
Limine entry can request `resolution: 2560x1600x32`; the CPU proof uses standard
VGA with explicit32MiB VRAM, not VirtIO's8MiB legacy VBE limit. An insufficient
physical mode fails clearly rather than scaling a1280x800 capture.

`--gpu` uses the separately verified root/non-jail Display-borrowing VirGL API.
`--gpu-mode WIDTHxHEIGHT` selects a real GPU scanout independently of the CPU
framebuffer; scale2 defaults to2560x1600. The previously qualified frontend
rasterized the whole scene on CPU into one GPU quad. The independent retained
window layers and bounded fallback now have the focused private-guest
qualification above, using software VirGL rather than a physical host GPU.
There is no GPU text rendering, hardware Mac GPU proof or60FPS claim. GPU initialization failures
are logged and fallback uses the **original actual** CPU mode; a too-small
fallback cannot satisfy scale2. Closing the GPU restores the original CPU
scanout. Native menu/window/cursor resource readback checks the rendered output.

Focused private proof commands:

```sh
python3 tools/desktop-apps.py --iso PRIVATE-HIDPI.iso \
  --binary target/x86_64-unknown-none/release/minikwm \
  --evidence build/desktop-evidence --scale 2 --cpus 2
python3 tools/desktop-gpu.py --iso PRIVATE-GPU.iso \
  --binary target/x86_64-unknown-none/release/minikwm \
  --evidence build/desktop-gpu-evidence --cpus 2
```

Repeat with4CPUs at128MiB. Files/Settings proof verifies actual operations,
delete cancellation, original file retention, saved preferences reloaded after
a private reboot, exact physical32px Inter glyph coverage pixels and free-page
baseline restoration. GPU proof uses real native readback and PS/2 input;
active QEMU GL does not provide a CPU screendump, so presented output is
captured separately through private X11 rather than faking a GPU framebuffer
screenshot. The post-close CPU screenshot is real. Historical pre-client
snapshot/polish harnesses below are not evidence for these new app interfaces.

## Actual CPU framebuffer resolution

An opt-in `make image FRAMEBUFFER=2560x1600` adds the published Limine v8
`resolution: 2560x1600x32` entry option plus a separate 1280x800 CPU fallback
boot entry. `FRAMEBUFFER=1280x800` requests that mode directly; an empty value
preserves the original boot configuration. Only these two values are
accepted. Limine automatically chooses another available mode if a requested
mode is unavailable. No boot-protocol structure or display ABI was changed.

Use separate `ISO` and `ISO_ROOT` paths in the existing private build
container, for example:

```sh
make image FRAMEBUFFER=2560x1600 \
  ISO=build/cpu-hidpi.iso ISO_ROOT=build/cpu-hidpi-iso
python3 tools/minikwm.py --iso build/cpu-hidpi.iso \
  --out target/x86_64-unknown-none/release --cpus 2 \
  --resolution 2560x1600 --vga-ram 32
```

The proof requires the **actual Limine framebuffer and native WM dimensions**,
then compares real QEMU pixels and exercises real PS/2 focus/drag/keyboard
input, page staging, ownership/error cleanup and FPU/IRQ isolation. The
optional `--vga-ram` provisions only this disposable standard-VGA test
device; guest RAM remains 128 MiB and all default process limits remain
unchanged. Default proof invocation retains the original QEMU device setup.

Both 2- and 4-CPU software-QEMU proofs passed at actual 2560x1600, initial
cursor 1280,800 and complete free-page restoration (28293/28261).
Explicitly selecting the same ISO's second boot entry also passed the full
proof at 1280x800 on 2 and 4 CPUs (28292/28260 free pages restored). Artifacts:
`build/gpu/cpu-hidpi-proof-2/native-644ru3_z`,
`cpu-hidpi-proof-4/native-7lu38q8u`,
`cpu-fallback-proof-2/native-aurdwc4z`, and
`cpu-fallback-proof-4/native-lgfizj9j`.
`build/gpu/cpu-hidpi-make.iso` contains the byte-identical tested kernel and
boot configuration; `cpu-fallback-8893445.iso` selects the fallback entry.

This proves genuine CPU framebuffer resolution, **not scale2 typography,
native UTM high-resolution presentation or physical GPU acceleration**.
The current stopped C309 UTM guest was not changed. UTM's green fullscreen
button can enlarge its resizable host window, but aspect-fit viewport scaling
of the existing 1280x800 guest does not create a 2560x1600 framebuffer or
HiDPI fonts. A later verified native bundle must combine its own frontend's
logical/physical scale contract with the requested mode and adequate VGA
memory; do not replace the first functional all-app release with an
unverified high-resolution image.

## Isolated build and historical native proof

Use the existing ARM-native `minik-storage-dev` image. From this checkout only:

```sh
docker run --rm --pull=never --network none \
  -e CARGO_BUILD_JOBS=2 -e CARGO_TARGET_DIR=target/minikwm \
  -v "$PWD:/work" minik-storage-dev sh -c '
    mkdir -p build/minikwm &&
    make -j2 image OUT=target/minikwm/x86_64-unknown-none/release \
      ISO=build/minikwm/minik.iso ISO_ROOT=build/minikwm/iso \
      EMBEDDED_USER_DIR=target/minikwm/embedded \
      MICROPYTHON_BUILD=/work/build/minikwm/micropython &&
    CARGO_TARGET_X86_64_UNKNOWN_NONE_RUSTFLAGS="-C link-arg=-Tuser/linker.ld -C relocation-model=static -C code-model=small -C no-redzone=yes" \
      cargo build --offline --release --target x86_64-unknown-none \
        -p minik-apps --bin minikwm --example display-probe &&
    python3 tools/minikwm.py --iso build/minikwm/minik.iso \
      --out target/minikwm/x86_64-unknown-none/release
  '
```

Keep the Cargo invocations sequential, even when Make and compilation use two
jobs. The proof exclusively creates `build/minikwm/native-*/blank.img`,
formats it in a real guest, and installs **stripped copies** into a second,
new `desktop.img` via the existing stopped-image utility. Neither debug ELF
originals nor any existing/default/user VM disk is touched. Only this checkout
is mounted into the container. Every proof QEMU is stopped in `finally`.

The resulting directory contains `serial.log`, `format.log`, `evidence.json`,
and `01-before`, `02-focus`, `03-drag` screenshots in both original QEMU PPM
and losslessly converted PNG. No browser or generated illustration is used.
The test verifies actual title-bar/cursor pixel colors, focus, exact drag
geometry and real QMP `input-send-event`/`send-key` delivery through QEMU's
i8042 PS/2 devices. In the default QEMU mode, the system window moves from
(30,64) to (130,124), the cursor moves from (640,400) to (230,136), and title
colors change from inactive to active.

It also tests invalid/overflowing spans, user/kernel/read-only copy addresses,
exclusive ownership across processes, non-root/jail denial, release/reacquire,
fault/exit/kill/identity/jail retirement, unchanged free-page baselines,
original serial commands, disk IRQ diagnostics and the original x87/SSE2
context-isolation probe. No process/page/task/stack/I/O budget is raised.
The emulator explicitly reports its existing FOP/FIP/FDP and unmasked SSE
exception limitations; those are not claimed as newly verified capabilities.

Focused host tests inside the same toolchain:

```sh
rustc --test kernel/src/display_format.rs -o /tmp/display-format && /tmp/display-format
rustc --test kernel/src/ps2_packet.rs -o /tmp/ps2-packet && /tmp/ps2-packet
cargo test --offline -p minik-apps --lib -p minik-abi
```

For existing serial/IRQ regressions select the private ISO explicitly:

```sh
MINIK_TEST_ISO=build/minikwm/minik.iso \
  EMBEDDED_USER_DIR=target/minikwm/embedded python3 tools/smoke.py
MINIK_TEST_ISO=build/minikwm/minik.iso python3 tools/device-irqs.py --cpus 2
```

## Viewing the actual guest interactively

After a successful proof, copy its stopped `desktop.img` to a **new disposable**
path, substituting the reported `native-*` directory. Do not copy/mount a running
VM disk and do not use `build/minik-data.img`. For example, inside the toolchain:

```sh
test ! -e build/minikwm/manual.img &&
  cp build/minikwm/native-REPLACE/desktop.img build/minikwm/manual.img
```

Launch a private guest with loopback-published VNC and serial shell:

```sh
docker run --rm --pull=never --network bridge -it \
  -p 127.0.0.1:5909:5900 -v "$PWD:/work" minik-storage-dev \
  qemu-system-x86_64 -machine pc -cpu qemu64,+nx,+rdrand \
    -m 128M -smp 2 -rtc base=utc -no-reboot -nic none \
    -vnc 0.0.0.0:0 -serial stdio -monitor none \
    -cdrom build/minikwm/minik.iso \
    -drive if=none,id=data,format=raw,file=build/minikwm/manual.img \
    -device virtio-blk-pci,drive=data,disable-modern=on \
    -device isa-debug-exit,iobase=0xf4,iosize=0x04
```

Connect a VNC viewer to `127.0.0.1:5909`; no authentication is provided by this
local disposable viewer endpoint, so keep the published bind on loopback.
At the serial `minik>` prompt run `/data/minikwm` as root. The physical keyboard
and pointer events from the QEMU viewer control the desktop; typing an ANSI
arrow escape sequence on the serial shell does not. Escape in the viewer exits
the WM; `halt` on serial shuts down this guest.

## Additive protocol v1

All records are `repr(C)`, initialized integer fields without padding. Calls
use existing `int 0x80` number/result RAX, first argument RDI; RSI/RDX/R10 must
be zero. Negative results are existing Minik errors. The four calls require
root **and** no jail. Ownership is a process PID lease, shared only with that
process's threads, never inherited by spawned processes.

| Number | Call | RDI / result |
|---|---|---|
| 245 | `DISPLAY_ACQUIRE` | Writable pointer to `DisplayInfo`; zero on success, `BUSY` if leased, `UNAVAILABLE` for absent/unsupported framebuffer or i8042 initialization failure |
| 246 | `DISPLAY_SPAN` | Readable pointer to `DisplaySpan`; zero on success |
| 247 | `DISPLAY_INPUT` | Writable pointer to `DisplayInput`; one for an event, zero for none |
| 248 | `DISPLAY_RELEASE` | Zero; releases lease, reports controller-restoration failure if any |

`DisplayInfo` contains eight u64 fields: actual width, height, pitch, bpp,
red/green/blue shifts and maximum span (1024 pixels). There is deliberately no
physical address or user device mapping. `DisplaySpan` contains four u64 fields:
x, y, count, pixels pointer; pixels are native-endian u32 values `0x00RRGGBB`,
independent of the hardware channel shifts. A span must be 1..1024 pixels,
fully within one physical scanline. Coordinates, addition, buffer pointers
and reserved arguments are checked; a complete bounded user copy precedes
device writes, so a failed copy produces no partially uploaded span.

`DisplayInput` is six 64-bit fields: kind, key, signed dx, signed dy, buttons,
cumulative errors. Kind 1 is raw translated PS/2 set-1 scan code (bit 8 extended,
bit 7 release); kind 2 is relative motion (positive y down) and three button
bits; kind 3 reports detected input loss and cancels any current drag.
ABI 249..254 remain unused; 235..244 are not used by display. Existing ABI
layouts, numbers, signed binaries and original security boundaries remain
unchanged. `user/src/display.rs` provides a safe lease/Drop wrapper.

## Mapping, input bounds and retirement

Bootstrap validates RGB memory model 1, exactly 32 bpp, three nonoverlapping
8-bit masks, aligned pitch at least width*4, nonzero geometry, checked arithmetic,
at most 64 MiB framebuffer bytes, physical alignment and containment in the
Limine framebuffer-reserved memory-map entry. The existing direct mapping is
walked in full and checked for present/writable/expected physical leaves
before modification. Its containing leaf mappings become supervisor-only
and NX, including any inherited huge leaf, while preserving Limine's cache
attributes; no absent mapping is
created, no read-only mapping made writable, no differently cached alias added,
and no MMIO frame charged to or retired as owned RAM. Publication precedes AP
startup and user address spaces. The MMIO mapping is permanent kernel state,
not a per-process allocation. Unsupported/missing modes leave serial boot
functional with an explicit diagnostic.

Each upload uses at most 4096 bytes of kernel/user scanline scratch, not a
full-framebuffer copy. The user WM redraws dirty rectangles and cursor regions;
it has no heap requirement. Under the existing global gate and exclusive task
lease, display calls neither await nor retain user pointers across scheduling.
Existing IRQ top halves, FPU hooks, IOAPIC routes, PIC masks and EOIs are not
modified. Baseline 128 MiB, 512 owned frames per process, 16 processes and
32 tasks are unchanged.

Input supports QEMU PC's i8042, translated set-1 keyboard and standard
three-byte relative PS/2 mouse. Acquisition saves the controller command byte,
enables clocks/translation, disables keyboard/mouse IRQ generation, and enables
mouse reports with acknowledged device commands. Input is genuinely polled,
not delivered by a new IRQ route: each call reads at most 64 hardware bytes,
the parser stores only three mouse bytes and bounded keyboard-prefix state,
the WM handles at most 32 events before repainting and sleeps 4 ms when done.
No new software event queue can grow without bound. Controller waits and
initialization drains are bounded and fail explicitly.

Modular clients still acknowledge every event, but an unchanged validated
display list and view do not trigger another CPU repaint. This avoids
repainting an entire client window for visually unchanged key releases.
Surface-backed frames always repaint: their pixel content can change without
changing the display-list commands. Existing frame buffers and bounds are reused.

Changed modular frames damage the old and new bounds of each changed drawing
operation, rather than automatically repainting the entire window. Up to eight
overlapping/coincident regions are coalesced; exhausting that fixed budget
conservatively unions all outstanding damage. Removed text and moved carets
therefore erase their previous pixels. Background/view changes repaint the full
client, and changed host geometry/focus/visibility still repaints the window.
Surface references always damage their pixel bounds even when their commands
are identical. Stationary text preserves its identical prefix, and its suffix
only when the character positions remain identical. Every region is recomposited
from the complete validated retained scene, preserving overlays and occlusion.
The immutable retained list is revalidated once per repaint, not once per
scanline; every incoming frame still undergoes complete validation before commit.
Frame credits and the wire protocol are unchanged. With `--trace`, `gui: paint`
reports actual region count, logical pixel area and synchronous composition time.

Parity/timeout flags, keyboard overrun bytes, packet sync errors and PS/2 mouse
overflow produce a loss event with a saturating error count. Hardware FIFO
losses not reported by the controller cannot be detected or reconstructed;
very fast input during a long repaint/CPU stall can be lost. Partial packets
are discarded on detected loss or lease retirement. No lossless-input or
hardware-portability guarantee is claimed.

Normal release, process exit, fault, native kill, jail entry and dropping root
identity all discard parser/ownership state, disable mouse reports, restore
the saved controller command byte and drain pending bytes. Cleanup failures
are logged/returned rather than hidden; lease state is still retired. Firmware
mouse settings are reset to standard defaults on acquisition, not restored as
an arbitrary previous mouse driver's session. There is no other PS/2 consumer
in the baseline kernel. This is intentionally separate from serial/PTY input.

## Native graphical browser

Run `/data/minikwm browser` as root. The third desktop window is a native
1080x600 window at 1280x800, rendered directly through the existing display lease:
it does **not** launch `browse` in a terminal or paint a simulated screenshot.
The other two desktop windows and their pointer/title dragging remain available.
`browser` and `term` are mutually exclusive; ordinary `/data/minikwm` and
`/data/minikwm term` retain their original behavior.

Only the focused browser receives the real PS/2 US-layout keyboard:

| Input | Action |
|---|---|
| Ctrl-L | Clear and focus the URL entry; type an absolute HTTP(S) URL |
| Enter / Backspace / Escape while editing | Fetch / delete last byte / cancel editing |
| Up/Down or k/j | Select and reveal an actual link or script-bearing button |
| Enter outside URL editing / page click | Activate the selected / hit-tested DOM element |
| b or Backspace outside URL editing | Re-fetch the previous page and restore its scroll/selection |
| r | Re-fetch the current page without adding history |
| PageUp/PageDown; u/d | Scroll one actual pixel viewport; 18 pixels |
| F6 / mouse click | Cycle / select desktop focus |
| F10 from any focus | Close the entire desktop, after any active fetch returns |

An optional initial URL also works: `/data/minikwm browser http://HOST/PATH`.
An empty initial view accepts typing immediately. Escape cancels URL entry,
not the browser; use F10 to close. URL entry is append/backspace only, not a
general text editor. It displays the tail of long addresses, but navigation
retains the full bounded URL.
Enter without a selected link and reload without a page issue no navigation
request. These owned operations can briefly show the loading placeholder,
but never leave it permanently active. History-full navigation is rejected
before issuing a request, without silently discarding an entry.

The browser reuses `minik_user::http::Client`, `Url::resolve` and the existing
HTML entity decoder, including real DNS/TCP, verified TLS,
redirect resolution and HTTPS-to-HTTP downgrade rejection. Redirects update the
address to the actual final URL. The graphical page now uses our own structured
DOM/parser, CSS cascade, box layout, paint list and source-parsed JavaScript
interpreter in `apps/src/engine/`. Head/style/script/comment contents are not
rendered as text. Inline scripts execute and can change real page pixels.
The separate serial `browse` text renderer and its escapes remain unchanged.
Graphical page text preserves valid UTF-8 and measures/wraps Unicode scalars.
ASCII and a bounded DejaVu Latin supplement cover Spanish accents and selected
punctuation; unsupported scalars draw one `?`, and nonbreaking spaces retain
their advance without becoming break opportunities. Unsafe control scalars
become one `?`; invalid UTF-8 fails visibly. Matched runtime fonts can supply
additional cmap glyphs; full Unicode shaping remains unsupported. Text never
injects terminal commands. Non-HTTP links are not selectable.

The fixed budgets are **256 KiB buffered HTTP body**, **4 KiB HTTP headers**,
**512 DOM nodes by default**, **128 CSS rules**, **2048 paint operations**, **96 KiB shared
page/source/string arena**, **64 interactive elements**, **1100-byte URL storage**
(the existing URL parser additionally limits host to 253 and target to 768
bytes), and **16 previous pages**. Rendered-line/link overflow displays
`PAGE ERROR`/`TRUNCATED`; HTTP body/header/budget overflow is an error, not a partial success.
Full history refuses navigation without silently discarding old entries.
Only the existing explicit `--desktop-profile` selects a 2048-node DOM arena
under its existing 2048-page self-quota; normal process quotas and 64 KiB stacks
are unchanged. Invisible backgrounds do not consume paint records. Contiguous
same-line/style text with exactly one source space shares a paint without
rewriting DOM text; wrapping, multiple spaces and element boundaries remain distinct.
Back and reload fetch real content again; there is no cache or offline history.
Transport, TLS, malformed/truncated response, unsupported encoding/type and
invalid URL failures visibly retain the previous page with `ERROR (PAGE
UNCHANGED)`. HTTP 4xx/5xx pages display their actual body and an `HTTP ERROR`
label. There is no fabricated guest response or error-as-success fallback.

Browser operations that can load a document or resource now run on one
exclusively owned native worker, including link callbacks, timers, scrolling
and viewport changes. The WM paints `LOADING ASYNC`, the actual
DNS/connect/TLS/HTTP or document-work stage, elapsed time, total decoded body
bytes and request count. After the real document arrives it also paints a
separate immutable HTML-text preview, never a concurrently mutated
DOM/image/font cache. Dragging, focus, other windows and closing remain
on the WM task. Ctrl-L can edit a new URL during loading; Enter cancels the
old request and keeps just the newest queued navigation. Escape cancels;
back/reload can cancel and queue their operation. Unsupported type-ahead
commands are not replayed after loading. PS/2 loss reports a retry diagnostic.

Each owned operation has a **30-second cooperative work budget**, covering
its document, redirects, resources and checked CSS/layout/font work. Existing shorter operation timeouts,
receive/read bounds, verified TLS and default process/frame/64 KiB stack
limits are unchanged. Receive waits use nonblocking kernel reads followed by
a 10 ms sleep of the worker task. This matters because the current kernel
retains a per-process I/O lease across a suspended syscall: merely moving a
blocking read to another thread still stalls each WM syscall/repaint row.
Nonblocking receives release that lease between polls. TCP send/ACK operations
are **not retried** on a short polling timeout, which could duplicate or lose
partially acknowledged data. Existing connect/send calls can still pause the
WM for their bounded timeout (normally up to 3 seconds); this is not a fully
asynchronous kernel networking/TLS state machine. Cancellation is checked
between operations and receive polls, not during that kernel-held lease.
This is not forced preemption: CSS traversal polls between groups of 16 nodes,
layout polls at existing work steps, and font discovery polls between bounded
units/sources. HTML decoding, the existing bounded JS interpreter, an individual
font/image decode and final glyph rasterization are not preempted by a timer.
Final rasterization/painting still run on the WM task and can delay input; 30s
is therefore not a hard end-to-end or repaint deadline. A single-arena cancellation clears the partial
page, scripts, fonts and images, retains the previous URL/history depth, and
visibly says `CANCELLED: VIEW CLEARED; PREVIOUS URL/HISTORY RETAINED`; it does
not pretend to restore a page snapshot. A preview is text from the current
actual response, not a restored previous page. Window close relinquishes its reference and signals cancel;
the detached task retains its page/control mappings until it retires.
Reopening before retirement can visibly report a busy loader; retry afterward.
The existing TLS allocator lease and image decoder guard remain exclusive;
font decoder scratch is caller-owned, not borrowed from another UI task.

Page construction initializes its existing two-page model mapping in place
rather than passing a complete Page through nested `Result` temporaries.
Fallible client/storage/cache acquisitions retain RAII ownership before field
initialization; the backing arena transfers last and still drops last. A failed
TLS preallocation also drops the fully initialized model. The mapping count,
page limits, worker ownership and defaults are unchanged; memory diagnostics
include the model mapping now present when the snapshot runs.
`CARGO_BUILD_JOBS=2 python3 tools/test-browser-constructor-host.py` compiles the
actual constructors and Engine/VM with explicit HOST syscall/cache shims,
checking all acquisition failures, drop order, close/reopen and both profile
configurations. It is not native stack/admission qualification: the next native
build must establish the complete constructor/callee chain and stack margin.

The preview reuses `minik_user::html` and contains at most 192 lines of 76
ASCII columns in its own four-page mapping. Non-ASCII source text follows
that renderer's escaped-byte representation. `TRUNCATED` is explicit.
Up/Down/j/k and PageUp/PageDown scroll it during loading. It is **read-only**:
displayed link URLs are not clickable and scripts/forms/images do not run in
this text view. Normal completed DOM pages retain their existing interactions.
If document work reaches its deadline, partial paints are discarded and the
real response text remains with `HTML TEXT FALLBACK`, its HTTP status and
explicit incomplete CSS/JS/image diagnostics, not `PAGE LOADED`. R retries,
Ctrl-L navigates, B goes back; Escape during a load still discards that load.
The snapshot is published once with release/acquire ordering; it is never
reused as writable DOM storage, and closes/cancellation retire its mapping
with the existing worker lifecycle.

The exact public `https://www.apple.com` stock5170 reproduction received HTML
and nine stylesheets (2506 nodes/3007 CSS rules), but remained blank through
95s while optional scripts/font/layout work had not published the page. Its
unchanged `HTTP BODY` label was not evidence that the document was still
downloading. The isolated first candidate showed actual Apple/iPhone text in
the framebuffer at 4.03s (snapshot ready at 2.44s), and retired at 30.28s with
HTTP 200 and a text fallback. Apple reported unsupported JavaScript syntax/API;
this is not full Apple CSS/JS compatibility or a modern-browser claim.

`tools/apple-browser-native.py` copies the stopped frozen companion, optionally
adds a separately named candidate ELF only to that new private copy, and
records real stage/phase times, framebuffer PPM/PNG, pcap and exact reclamation:

```sh
python3 tools/apple-browser-native.py --iso build/apple-baseline/stock.iso \
  --disk build/apple-baseline/stock.img --binary build/apple-candidate/minikwm.full \
  --label candidate --cpus 2 --require-content --exercise \
  --evidence build/apple-proof --source-sha "$MINIK_SOURCE_SHA"
```

Set `MINIK_SOURCE_SHA` from the host checkout's `git rev-parse HEAD` and pass
`--source-dirty` when applicable; a container need not mount the host gitdir.
Repeat with `--cpus 4`. This public-URL check needs authorized network access;
offline fixtures below do not. `--require-content` checks actual native Apple
text glyph pixels, early first paint and bounded retirement, not a serial
success string alone. `--exercise` physically scrolls/restores the source text,
reloads, cancels, retries the actual URL and exits during its resource load.

`apps/examples/browser-request.rs` is a document-only native diagnostic:
it records actual stage/host/monotonic time, final HTTP status/body size or
the actual error and elapsed time. Host curl success is not guest TLS/HTTP
evidence. The own bounded engine remains unchanged: an HTTP 200 response
does not imply support for arbitrary React/modules, CSS, JS APIs or media.
Explicit non-text MIME types are rejected. Missing MIME is interpreted as an
HTML fragment; `text/plain` becomes a preformatted DOM node without interpreting
tags or entities. A DOM parse/budget failure shows the partial page with an
explicit page error; transport failures preserve the previous page.

### Own engine features and compatibility limits

HTML supports nested block and inline elements, headings, paragraphs, sections,
lists, links, buttons, `br`, `pre`, IDs/classes, quoted/unquoted attributes,
entities, inline style and style blocks. Common repeated `p`/`li` tags close
implicitly. This is not the HTML5 tree-reconstruction algorithm: no table
layout, forms, Unicode shaping, accessibility tree or iframe.
Parser-only consumers default to scripting disabled and parse `noscript` fallback
markup. The native Browser explicitly enables scripting before HTML parsing:
`noscript` is retained as raw text without fallback element children or asset
requests. A later unsupported script/API never enables that fallback.
`video`/`source` retain source URLs, `controls`/`muted` and integer width/height.
Video has a real document-pixel box (320x240 default) for native frame/control
composition; source/fallback children are not painted as bogus video content.

`img` and `picture/source` use the native HTTP owner and unchanged TLS policy.
Only HTTP(S) resources are accepted: a remote page cannot read local files,
data URLs or execute external SVG content. JPEG and PNG MIME/signatures must
agree; PNG chunks/CRCs and JPEG termination are checked before decoding.
JPEG retains viewport-selected IDCT samples rather than full-resolution
color planes; PNG and progressive JPEG must fit the bounded working arena.
At most 32 images and 512 KiB of mapped RGBA pixels are cached in total.
Eviction, navigation and reload unmap retired pixels. The loader owns the
entire page/cache until completion; the WM never paints stale worker-owned
pixels, and cancelled navigation clears its partial cache. Scratch mappings are
released after each decode, capped by current owned-frame headroom (16 pages
reserved) and at most 256 KiB normally or 4 MiB in the existing desktop profile.
Insufficient headroom is an explicit logged image failure, not a quota increase.

Source selection supports `x`/`w` srcset descriptors, px/vw sizes and
min/max-width/height picture media conditions using the actual native DPR.
Replaced-element intrinsic ratios, centered `object-fit` fill/contain/cover/
none/scale-down, physical row clipping and enclosing-link hitboxes share the
document's logical geometry. Inline SVG supports viewBox, filled paths
(`M/L/H/V/C/S/Q/T/A/Z`), rectangles, polygons, fill rules and matrix/translate/scale.
Elliptical `A/a` commands use SVG endpoint-to-center conversion with rotation,
large-arc/sweep flags and automatic radii correction. Zero radii become a line;
coincident endpoints omit the arc. Adaptive chords and f32 point quantization
share a 0.25 physical-pixel tolerance under the current transform. Flattening
or numerical precision that cannot fit the unchanged 512-point budget fails
explicitly. Pinned no-heap `libm` 0.2.16 supplies freestanding arc math.
Quadratic/cubic curves use bounded de Casteljau subdivision instead of a fixed
16 samples per command. Bernstein control deviations bound chord error,
including collinear reversals, within the same physical-pixel tolerance.
Subdivision uses 16 pending intervals and at most 1024 visits per curve without
raising the 512-point limit. Source, image decoder and SVG failures retain their
own reasons in native logs; only actual host/HTTP failures use HTTP diagnostics.
It rejects strokes, references, filters, gradients, embedded images and
unsupported attributes explicitly; it is not full SVG or full Apple rendering.
The SVG subset requires `object-fit:fill`; other SVG fits fail explicitly.
ICC color management and EXIF orientation are not implemented.
Site assets are fetched at runtime and never bundled. The MIT codec notice
is in `apps/image/NOTICE`.

`tools/images-browser-native.py` checks own JPEG/PNG/SVG framebuffer pixels,
responsive source selection, local-file rejection, navigation reset and
complete frame restoration after exit using a read-only ISO and private disks.

CSS supports tag/universal/ID/class compound selectors, descendant, child and
adjacent/general sibling combinators, and comma groups. Static pseudo-classes
include `:root`, `:empty`, first/last/only-child, positive integer `:nth-child(n)`
and the bounded structural `:has(:nth-child(n))` subset. Attribute presence,
equality, token, language-prefix, prefix/suffix/substring tests and `i`/`s` flags
require an explicitly supplied optional `Attribute` arena through
`Engine::with_attributes`; legacy callers diagnose attribute selectors instead.
Attribute storage exhaustion is an error, and `set_attribute` updates stored
values without changing default arenas. Cascade is per property, specificity then source order;
inline declarations and `!important` have explicit priority. Color and font
size inherit. Supported properties: display (`none`, `block`, `inline`, bounded `flex`/`grid`), color,
background(-color), font-size, fractional pixel width/height, margin/padding
shorthands and four edges, solid border/width/color. Colors are #RGB/#RRGGBB
and a small named palette, plus opaque comma/space `rgb()` with numeric or
percentage components. Fractional lengths round to the integer native raster.
Alpha colors remain unsupported. Layout is a simplified border-box block flow with
word-wrapped inline text and bounded inline decorated boxes, not full CSS
inline formatting/margin collapsing. No floats, general affine transforms, dynamic pseudo-selectors,
font families, alpha colors or rounded corners in this isolated layout unit, or
animations. Unsupported/invalid CSS declarations are ignored and counted in
the visible `CSS IGNORED` compatibility diagnostic. Balanced unsupported
at-rules are skipped as whole units except supported `@media` groups.
Nested conjunctions of pixel min/max width/height with optional `screen`/`all`
are retained with per-rule conditions, preserving source order across inactive
groups. `layout` supplies width; hosts call `set_viewport` for actual height.
Fractional media boundaries use ceiling/floor comparisons, not rounded lengths.
Media OR lists, `not`/`only`, other features and other grouping rules remain
explicitly diagnosed, never flattened unconditionally.
The bounded scoped custom-property subset supports inherited ordered values,
`!important`, `var(--name, fallback)` and at most eight resolution levels.
Variables resolve in their defining element's scope and honor matching selectors,
media conditions, inline mutations and per-element `!important`. Cycles, missing
values without a supported fallback and unsupported value syntax are counted.
General token-stream substitution inside larger expressions is not implemented.
The explicit exception is fixed-pixel logical padding: padding-inline/block
accept one or two px values or bounded additive/subtractive calc expressions,
including scoped var leaves. Inherited custom values resolve in their defining
element, not a descendant's overriding scope. Percentages, font-relative padding,
multiplication/division, cycles and negative padding remain diagnosed.

Grid supports row-major auto-placement in up to eight px, positive decimal-fr
or min-content columns, fixed `repeat` of one or more tracks, and `minmax` with a
pixel minimum and pixel/fr maximum. Single-track auto-fill/fit repetition uses the
actual available width and fixed track minima; auto-fit collapses unused tracks.
The eight-track bound applies to the remaining tracks, not empty collapsed ones.
It supports row/column gaps, implicit auto-height rows, `justify-items`,
`align-items` and `place-items` stretch/start/end/center, plus distributed tracks.
It measures automatic min-content floors before distributing fractional tracks,
then lays out actual children and interactive bounds; no paint-only repositioning.
Min/max-content measurement also handles indefinite fractional tracks, including
Grid inside a Flex automatic-minimum pass. Shared unsupported Flex direction/wrap
metadata does not reject an element whose final display is Grid.
Placement beyond the first-cell layers described below, spans, multi-track
auto-repeat patterns, nested repeat, unsupported intrinsic tracks/minmax forms,
explicit rows, explicit auto-flow and excess tracks return
`unsupported grid sizing or placement`. These errors cannot silently become
auto-placement. Grid and Flex share the unchanged layout/measurement budgets.
Natural row measurements retain item bounds instead of repeating subtree passes.
Auto-height stretch-column Flex uses a direct pass only when bases clamp to
automatic content minima; definite heights, other alignments and zero explicit
minima retain the general algorithm. Grid adds only eight-track scratch arrays,
not per-node/per-depth item arenas.
Fixed repeat counts are `1..8`, and the fully expanded list still fits the existing
eight-track arrays. Balanced tokenization retains whitespace inside `minmax`;
empty patterns, zero counts, nested repeat and excess tracks remain explicit
errors. `tools/fixtures/grid-repeated-pattern.html` independently checks repeated
px/fractional pairs, implicit rows, hits and responsive media changes. Browser
geometry matches all six items at both desktop and 140px viewport widths.
Mutation also checks surrounding explicit tracks, positive `minmax` floors,
minimum overflow and the exact eight-track boundary, with cache-on/off parity.
The retained Apple and EngineerGame sources use only single-track repeat, so this
general prerequisite adds no claimed new visual correction on those pages.
Selector backtracking has a 512-step per-match bound with an explicit resource
error; structural `:has` traversal uses the same numeric bound.

Width/height and positioning insets support fractional px, percentages, em/rem,
vw/vh and at most eight levels of additive/subtractive `calc()`. Dimensions
resolve against the real containing block, current font/root font or viewport,
not guessed page-specific constants. Indefinite percentage block heights remain
auto. Whole-value custom properties can supply these expressions; token-stream
`var()` expansion inside `calc`, multiplication/division and other units are
diagnosed, not treated as supported. Fixed-pixel min-height/max-width/max-height
constraints, signed pixel margins and block/Flex/Grid auto margins are supported.
Flex freezes maximum as well as minimum violations; relative item offsets do not
alter distributed targets.
Single-line Flex also supports row-reverse/column-reverse without changing DOM
painting order. Reversed placement preserves physical margins and distributes
auto margins on the correct main-axis edge; logical start/end remain distinct
from flex-start/flex-end in the horizontal-LTR subset. Absolute sole-item static
alignment follows the same reversed axis. `reversed-flex.html` matches all nine
browser targets, with cached/uncached, mutation and linked-hit checks. No larger
node, Style, Paint or intrinsic cache is needed. Wrapping remains unsupported.
With reverse-direction support the unchanged Apple snapshot still completes:
15,900 operations/10,938 measured bytes/531 paints/449 cache hits. EngineerGame
remains at8,301 operations/1,163 paints/373 hits. Native text is1,104,221 bytes,
with unchanged data/BSS and frame sizes;275 page-rounded LOAD pages add one
page over the translation unit. No QEMU run or complete visual parity is claimed.

The subsequent native stack fix separates non-recursive style/positioned-box
preparation from recursive traversal. Normal layout retains only the original
width/height for restoration, not whole Style copies; border painting borrows
Style. Positioned child traversal retains scalar containing boxes rather than
the full positioned-layout closure at every ancestor. No stack, depth, operation,
quota, arena or layout guard is increased.
The exact faulting native artifact had808/840-byte layout-node/contents frames,
plus664+1,384 bytes per positioned ancestor. New native frames including saved
registers are232/664, and168+56+136 for positioned traversal; the1,336-byte
positioned-box helper is one-shot. Flex/Grid/measurement frames are1,656/1,320/248.
`tools/test-layout-stack.py` consumes demangled GNU x86-64 objdump output without
launching QEMU. It rejects the preserved faulting artifact's71,280-byte modeled
32-level normal chain and accepts47,488 bytes for the new binary, including
temporary work and16KiB runtime allowance. It checks the existing per-path guards
separately; this static frame evidence is not a substitute for combined guest proof.
A deep positioned/normal/Flex host regression preserves geometry, linked hits,
percentage-size restoration and repeated layout. The unchanged Apple/EngineerGame
host results remain15,900/8,301 operations. Node/Style/Paint/cache and10,720-byte
BSS remain unchanged; the native ELF is274 LOAD pages. Combined native rerun
belongs to the coordinator; this unit launches no QEMU.
For a locally generated demangled disassembly, run
`python3 tools/test-layout-stack.py path/to/minikwm-disassembly.txt`.

Inherited white-space normal/nowrap now distinguishes soft wrap opportunities.
Nowrap keeps whitespace collapsing but makes min-content measurement include the
whole unbroken label and prevents final scalar splitting; explicit br and the
existing pre adapter are preserved. Other white-space modes remain unsupported.
This fixes the authored min-content Grid CTA collapse without special Apple
selectors or guessed widths. Its actual buttons declare nowrap plus logical
padding calc(var(--padding) - var(--border)), previously ignored. The independent
nowrap-grid-ctas fixture checks full labels, padding, links, mutation and
cached/uncached geometry; its browser JSON records honest font-width differences.
On unchanged Apple the two first CTA widths grow52/62 to144/154 with padding
11/21/11/21 and single-line text. Chrome's actual SF Pro Text reference is
130.71875/140.609375, padding identical; remaining width/height differences are
not claimed resolved by fallback-font geometry. Apple still completes15,898
operations/525 paints/451 cache hits; EngineerGame remains8,301/1,163/373.
The white-space byte fits existing Style padding: Node456/Style276/Paint48 and
the84-byte cache stay unchanged. Native stack-frame regression remains47,488
bytes including temporary work and16KiB runtime allowance; no guard is raised.

Relative positioning offsets actual layout origins while preserving flow.
Absolute/fixed elements are excluded from normal/Flex/Grid flow, then laid out
against the nearest positioned ancestor's padding box or viewport. Explicit
insets stretch auto dimensions; the supported block/inline subset supplies real
shrink-to-fit measurements. Absolute children of single-line row/column Flex
containers use sole-item static-position alignment in the parent's content box;
only unspecified axes use that position and siblings keep their normal flow.
Unsupported intrinsic sizing and unspecified Grid static-position alignment
remain errors. Nonnegative z-index0..32766
is supported with explicit stacking contexts and DOM tree order;
positioned-auto descendants do not incorrectly isolate their positive-z children.
Static Flex/Grid items also establish a context when z-index is specified.
The128-bit keys cover the first four context segments; equal truncated keys
use bounded DOM ancestry comparison for deeper contexts rather than rejecting
a valid fifth level. Two32-node ID arrays are comparison scratch only, with
no larger paint keys or per-depth layout arenas. Hit order remains paint order.
Stack keys are retained once per node rather than enlarging every paint record.
Painting order and hit order agree.

Translation transforms support translate/X/Y, translate3d with zero Z,
translateZ(0) and identity-linear matrix translations, with at most eight
functions. They use actual border-box percentages and existing relative/calc
lengths. Nonzero unitless translations, scale/rotate, nonzero Z and other
unsupported functions are ignored and counted, not approximated.
Transforms move actual descendant boxes and paints without changing normal flow.
They establish genuine implicit stacking contexts and absolute/fixed containing
blocks, including identity translations. A relative intermediate ancestor changes
absolute positioning but not the nearest transformed fixed containing block.
Ordinary non-replaced inline and display:contents boxes remain untransformed.
Horizontal-LTR logical inset aliases share physical-inset cascade priorities.
Original and transformed geometry both contribute to scrollable overflow;
negative transforms cannot silently shrink scroll extents. Subtree translation
preflights coordinate extents and operation costs before moving any box or paint.
`translated-layout.html` and its browser JSON match all nine independent boxes,
including replaced SVGs, transformed fixed descendants, absolute descendants,
identity transforms and following-flow preservation. Cached/uncached, mutation,
implicit stacking, original-overflow and atomic resource errors have tests.
Translation adds sixteen bytes per node (440 to456), with no larger Paint or
84-byte intrinsic cache: desktop8192-node mappings add32 pages, default512-node
mappings add two. The unchanged Apple snapshot completes in15,553 operations,
with its original1068x570 hero genuinely centered at x=-6 using source CSS;
EngineerGame completes in8,301. This is geometry evidence, not full visual parity.
Native translation evidence: text1,103,501/data3,280/BSS10,720 bytes and274
page-rounded LOAD pages. Measurement/Flex/contents/layout-node/translation frames
including saved registers are248/1,384/840/808/264 bytes. The original64KiB
stacks and layout guards remain unchanged; no native QEMU run is claimed here.

The host must render `Paint.fixed` in viewport coordinates and call
`hit_scrolled(x, viewport_y, scroll)` (retaining image-owner ancestor resolution).
Fixed paints do not extend document scrolling. This is a required integration
adapter, not a claim that the isolated branch changed the native browser host.
Legacy `clip:rect(...)` supports four bounded signed pixel/auto edges on
absolute/fixed boxes, with normal cascade and invalid-value diagnostics.
`Engine::paint_clip(paint, scroll)` returns their intersected viewport rectangle
without shifting text/image origins. The host must scissor the original paint
to this rectangle; hit testing already uses it. Fixed descendants escape clips
outside their fixed root. `clip-path` remains unsupported.
Overflow hidden/clip and independent axes clip actual descendant content to the
padding box, not the element's own background/border or the glyph/image origin.
Static intermediate overflow boxes do not clip absolute children whose containing
block lies above them. Clips also constrain hit testing and painted scroll extents.
Known-axis flags retain definite clipping while a partial auto-height layout
keeps its unknown vertical extent open; intrinsic scratch is never a final clip.
Computed visible/clip axes beside a scrollable axis become auto/hidden.
Auto overflow works where no scrolling is needed; actual scrollbars or scrolling
overflow report `unsupported nested scrolling overflow`, including unpainted boxes.
Nested scrolling controls and root/body overflow propagation are not implemented.
Scrollable overflow removes automatic Flex/Grid minima; clip retains them.
`overflow-layout.html` and its browser JSON match fixed boxes and linked hits,
with separate cached/uncached, partial/error recovery and mutation tests.
Overflow adds four bytes per node (436 to440): default512-node mappings still use
55 pages, while desktop8192-node mappings add eight pages. Paint/cache sizes and
quotas are unchanged. Its native ELF remains271 LOAD pages and10,720 BSS bytes;
Flex/contents/positioned frames are1,352/824/664 bytes, within unchanged guards.
Unchanged Apple still completes in15,480 operations with531 paints, and
EngineerGame completes in8,295. Eight bytes per node retain legacy clip metadata,
not extra paint storage.
The independent `absolute-flex-clip.html`/geometry JSON matches browser row and
column static positions exactly, including padding, border, margins and an
explicit-inset override. Tests retain zero-area screen-reader geometry and
partial-glyph origins rather than hiding labels or repositioning text.
Text-align left/center/right applies to each completed inline line, including
wrapped text and interactive bounds, within the existing simplified line-box
model; it is not general inline formatting, shaping or font-baseline equivalence.

`positioned-layout.html` and `positioned-layout-geometry.json` retain independent
browser measurements at400x200: relative container `(10,25,200,100)`, percent/em
child `(10,25,100,20)`, absolute calc child `(100,35,40,20)`, fixed header
`(0,0,400,44)` and unchanged following-flow y120 all match native geometry.
Shrink-to-fit widths differ by0.015625px. Centered text x differs by less than
0.003px, but native fixture line boxes are14px versus12px browser glyph bounds
with a1px baseline offset; this is not identical typography.

Native frame inspection motivated a conservative48KiB shared layout stack-work
guard, reserving16KiB of the unchanged64KiB stack for host/runtime frames.
Normal/Flex/Grid entries charge1920/3584/3584 bytes and positioned traversal1536.
Deep measured Grid returns `layout stack budget exceeded` and can navigate/reset,
rather than reaching an unsafe native recursion depth. No large recursion arrays,
arena capacity, process quota or global layout-operation limit were increased.
Static prologues and host tests are not a full-page native stack/memory proof.

`intrinsic-grid.html` and its geometry JSON retain independent browser boxes for
Grid-in-Flex, eight tracks, decimal fractions, zero minima, fill/fit repetition,
mixed fixed minima, item centering and max-content sizing. Native structural
differences are at most0.5px; shrinking auto-fit width330 to100 produces a real
second row, not clipped/repositioned paint. A separate padded/bordered auto-height
column matches browser boxes exactly. Glyph/baseline identity is not asserted.

Single-column Grid also supports fully specified first-cell layers:
`grid-area:1/1` and equivalent first/second-line start/end declarations.
All in-flow items must share that cell; mixed automatic/explicit placement and
other positions still diagnose rather than silently auto-place. Four independent
start/end cascade ranks preserve important longhands when an area shorthand
changes other components. Layered image and Flex overlay boxes in
`layered-grid.html` match browser `(0,0,180,100)` geometry. Zero-height automatic
rows remain distinct tracks before stretch. Placement metadata adds four bytes
per node, not an occupancy arena or recursion-sized array.

Image/SVG HTML width/height are low-priority presentation hints, not synthetic
inline CSS. A four-byte `ImageAttrs.hints` pair remains separate from decoded
intrinsic dimensions: ordinary CSS can override hints, `auto` can clear them,
and decoder metadata updates cannot erase unoverridden attributes. Video and
non-image legacy attribute handling is unchanged.

The manual `retained_snapshot_layout_probe` reads unchanged `page.html`/`site.css`
from `MINIK_LAYOUT_SNAPSHOT`, admits the full source with test-owned optional
arenas, reports the first failing node and matched declarations, and checks real
painting within existing work limits. It is not bundled site-specific fallback
markup and does not establish identical native Apple rendering.

`Engine::with_intrinsic_cache` accepts an optional borrowed arena of
`IntrinsicCache::EMPTY` entries, one per admitted node. No arena is allocated by
legacy/default callers. A profile owner can map8192 entries (672KiB) after its
explicit quota setup. A too-small enabled arena is an explicit resource error.
Entries contain exact available-width and specified width/height/maximum/display
keys and min/max/natural extents, never hashes. Each entry is28 bytes, with three
entries per node: an8192-node profile maps672KiB rather than the original384KiB.
Reuse requires zero margins. Percentage widths may reuse the exact available-width
key, including min/max measurements that ignore percentages. Percentage heights
may reuse an entry while their containing height is indefinite and layout ignores
that percentage; a later definite reference cannot use this entry. Other pending
dimensions and relative vertical insets are excluded because their containing-block
height is not part of this cache key. Every hit costs a layout
operation, and every layout clears entries before computing mutated styles.
Transient Flex percentage dimensions are restored instead of leaking between
measurements. Focused tests compare cached/uncached fixture geometry and paints,
resize and font mutation, explicit zero keys and resource recovery.

The three existing 28-byte records now form a fully associative LRU working set,
with the measurement mode encoded in spare flag bits. Exact noncanonical widths
can reuse an entry rather than repeating an entire subtree, without growing the
84-byte node cache or changing any arena or work budget. Pending percentage
heights retain their exact containing-height reference; equivalent resolved and
definite heights share a key, while zero and indefinite heights remain distinct.
No failed measurement is cached.

Intrinsic row Flex min-content passes constrain their children to min-content,
not the max-content width. Fixed-size non-replaced children avoid a redundant
intrinsic maximum pass, and definite nonshrinking rows avoid unused automatic
minimum passes. Actual child layout still runs and reports unsupported
descendants. `intrinsic-row.html` and its browser geometry JSON show a nested
min-content row at30.015625px (native30px) and exact40/60px fixed children.
On the unchanged full Apple snapshot, these changes correct the second promo
column to x534 and reach node1555 with414 paints; layout still reports the
20,000-operation limit. Unchanged EngineerGame completes in13,315 operations.
These host probes use the parser-only scripting-disabled mode and do not claim
complete Apple rendering or native visual equivalence.

This unit's freestanding ELF has1,088,461 text bytes,3,280 data bytes and10,720
BSS bytes, with271 page-rounded LOAD pages. Inspected native frames including
saved registers are248 bytes for measurement,1,048 for Flex,824 for node
contents and1,288 for positioned traversal; the existing shared48KiB guard
and64KiB stack are unchanged. These are static measurements, not a full-page
native memory/stack proof.

With the native scripting-enabled parser, definite-box intrinsic measurements
skip internal formatting that cannot affect the known extents. The final pass
still renders all descendants and reports unsupported layouts. Zero flexible
weight skips empty freeze/distribution scans. A one-byte node flag marks actual
absolute/fixed ancestry, so the positioned pass does not revisit ordinary
subtrees. These are semantic work reductions, not a larger operation cap.
The unchanged Apple HTML and eight successful stylesheets now complete:
2,506 nodes,2,966 rules,531 paints,15,534 operations,11,501 measured bytes and431
cache hits, with the actual iPhone JPEG's1068x570 metadata. Unchanged EngineerGame
completes in8,604 operations. GNU was not refetched after a genuine HTTP429.
These host proofs retain all admitted markup and visible compatibility errors;
they do not establish complete CSS support or native visual equivalence.
The freestanding build has1,087,117 text bytes and the same3,280 data/10,720 BSS
bytes and271 LOAD pages. Measurement/Flex/contents/positioned frames including
saved registers are248/1,032/808/648 bytes; existing stack guards remain unchanged.

On the retained full Apple source with original image/font prerequisites,
cache reuse removes the20k nested-header Flex failure. With genuine absolute-Flex
static positioning, unchanged source progresses to17101 operations,21047 measured
bytes,507 cache hits and433 paints. The next diagnosed blocker is Grid sizing at
`a#media-gallery-item-1-link`, not the header screen-reader label. This is not a
claim that the complete page rendered successfully or its paint adapter is wired.
The subsequent genuine first-cell media layering removes that Grid-sizing
failure; unchanged Apple next reaches the original20000-operation limit while
measuring gallery `noscript` fallback content (node1234,26363 measured bytes,
599 cache hits). No fallback content was hidden to avoid this limit.
Exact width-keyed natural reuse progresses to791 hits,444 paints and24375 measured
bytes, but still reaches20001 operations at the first gallery Flex overlay,
node1251. The primary unchanged iPhone JPEG now has an image paint at `(0,94)`
with570px CSS height; its predecode width300 is provisional intrinsic metadata,
not proof of a decoded/native displayed hero. Source completeness and appearance
remain separate from the fixture/cache geometry proof.

`display:contents` suppresses the element's box while preserving DOM selectors,
style inheritance and descendant links. Flex/Grid iterate flattened formatting
children; normal flow shares the enclosing flow. Boxless sizing, backgrounds,
positioning and legacy clips have no effect, and replaced image/SVG/video boxes
disappear. Tree-pointer traversal charges skipped wrappers without allocating an
item arena or recursion scratch arrays. Nested `display:inherit` inherits the
parent's computed display. `display-contents.html` and its browser geometry JSON
cover nested wrappers, links, Grid/Flex and following normal-flow boxes.

Inherited `visibility:hidden` suppresses painting and hits, not layout; a
descendant can explicitly restore `visible`. Hidden indexed backgrounds cannot
overwrite the first visible child's paint. Visibility uses cascade rank59
(60 slots), adds one Style byte without growing the current428-byte Node, and
does not add Paint fields. General nested scrolling controls remain unsupported.
Layout errors retain their original error/node and work bounds, but valid
partial paints are sorted by stacking and their extent is retained.

With these genuine formatting/visibility semantics, unchanged Apple still
reaches20001 operations at gallery overlay1251:430 paints,24375 measured bytes
and787 cache hits. Its primary JPEG has paint geometry, not decoded-image proof.
Unchanged EngineerGame completes with1182 paints,13018 operations and38278
measured bytes. The native build has1049989 text bytes,3224 data bytes,535008 BSS
bytes and389 page-rounded LOAD pages. This isolated binary still includes the
old TLS pool; the parent's separately owned TLS mapping fix is not included.
Native frames including saved registers are648 bytes for auto-column,1064 for
Flex,1336 for Grid,504 for node contents and1272 for positioned traversal.
Formatting traversal adds at most80 bytes along its helper call chain. Existing
stack guards and resource limits are unchanged; no native full-page or default
quota claim follows from these static frames.

The subsequent percentage-key reuse advances unchanged Apple to the second
gallery overlay1334:438 paints,23972 measured bytes and795 cache hits, still
20001 operations. Cached/uncached geometry matches six independent fixtures;
width32/80 and indefinite-to-definite-height transitions have focused checks.
`MINIK_LAYOUT_IMAGE_INTRINSICS=node,width,height;...` is optional manual-probe
metadata from a real decoder, not changed markup/styles or substitute assets.
Using the native-confirmed primary JPEG metadata487,1068,570 produces its actual
1068-by570 layout box without changing the gallery blocker. EngineerGame remains
complete at13018 operations. Cache size84, borrowed APIs, arena capacities and
work limits are unchanged. Native text is now1050245 bytes with the same389 LOAD
pages, data and BSS; the measurement frame including saved registers is200 bytes,
and the containing-height helper uses24 bytes before its bounded parent lookup.

`tools/fixtures/responsive-grid.html` is an independent fixture, not rewritten
Apple markup. Browser measurements at width400 yield column widths
96.65625/193.34375 and second-column x106.65625; native integer targets are
96/194 and x106 (less than one pixel apart). Width350 switches to one column
with item y0/30/70 and following-flow y110, exactly matching the browser.
Focused tests also cover nesting/media boundaries, mutation, scoped variable
definition scope, structural matching/backtracking, attributes and resource recovery.
This unit does not establish full Apple image/font/alpha equivalence or a
full-page native memory/stack guarantee. No process quota, stack size, page arena
capacity or global layout-work limit was increased.

The own flex implementation supports single-line row/column containers,
integer-pixel row/column gaps, integer nonnegative grow/shrink factors, pixel
or auto bases, the numeric `flex` shorthand (zero-percent basis), explicit
zero automatic minimums, main-axis auto edge margins, and start/end/center,
space-between/around/evenly main-axis alignment. Cross-axis alignment supports
start/end/center/stretch and auto edge margins. It uses the existing simplified
border-box/text measurement, freezes automatic minimum violations, and stores
temporary item targets in existing node bounds before emitting real paint and
interactive bounds. Integer raster targets differ by less than one pixel from
the independently measured fractional reference fixture.

Wrapping, reverse directions, baseline/safe alignment, fractional factors,
nonzero percentage bases, general min/max constraints, order, inline-flex,
aspect-ratio/replaced-element sizing and full CSS intrinsic flex fractions are
not implemented. In particular, indefinite nested flexible intrinsic sizing
returns `unsupported intrinsic flex sizing` rather than inventing a size.
Unsupported container wrap/direction/alignment retains explicitly diagnosed
legacy block rendering, not a claim that the unsupported flex behavior worked.
There is no new heap or per-recursion item array. Layout has separate bounded
20,000 visit/distribution steps, 384 KiB of measured source bytes, and a
1,000,000-pixel flex extent limit; these do not change the JS operation budget,
96 KiB page strings, 128 rules, 2048 paints, process quotas or 64 KiB stack.
Errors preserve explicit page diagnostics and navigation/reset recovery.

`tools/fixtures/flex.html` and `flex-geometry.json` record the independent
browser reference: row item coordinates `(10,50)`, `(115,45)`, `(240,40)`,
53.328125/66.671875-pixel shrink widths, and column coordinates `(80,185)` and
`(80,215)`. `tools/css-browser-native.py --flex` checks actual guest pixels,
real mouse link navigation, work-limit recovery and normal/pending-CSS-kill
reclamation. `--flex-baseline` captures the same fixture using the unchanged
pre-flex ELF. These fixture results are not real-site or Adobe equivalence.
The unchanged EngineerGame snapshot admits two rules from inline style node22,
then126 rules from external sheet node30 before exhausting the128-rule arena.
Its first excluded external selector is `.price.feat` at source byte20202.
Later inline node95 contributes no admitted rules; node96 needs two more rules
but fails at the already-full arena. `STYLES OK 0` means no **complete external
sheet** was admitted, not zero external rules. Partial external styles, including
matching flex rules, are retained with an explicit error. This unit neither
enlarges that arena nor drops/reorders rules; captures retain the limitation.
The release-based flex unit passes native two/four-CPU default1280 and actual
2560x1600 scale2 cases, plus a full-DOM desktop-profile1280 case. Ready/maximum
sampled owned frames are444/495 (default512),515/572 (profile1280),
and591/648 (profile scale2, unchanged2048 cap). Normal exit and pending-CSS kill
return exactly to each VM's prelaunch free pages. The real profile snapshot
retains1597 nodes/886 paints/64 links, with6736 layout steps and28407 measured
source bytes; its external stylesheet remains incomplete. This is
preserved bounded rendering, not evidence that the real page looks correct.
Final stripped ELF908912 bytes; SHA256
`e43bb4e0f34a2005a8f6eab115ade0cb183aed989c035c33238e861ce6595392`.
Native prologues including saved registers are408 bytes for layout_node,
728 for layout_flex,72 for flex_measure,696 for compute_node and unchanged200
for eval_inner; real32-depth JS error/recovery passes both CPU counts.

A read-only probe using the same balanced scanner, selector admission and native
entity decoder counts657 supported flat rules/677 selector entries across all
four eligible sheets: inline2, external653, inline0 and inline2. Their selectors
occupy8917 bytes and declarations49238 bytes;36724 markup-retained string bytes
plus57677 copied external bytes total94401, within the unchanged98304-byte pool
with3903 bytes spare. It also counts979 unsupported rules/blocks; complete
admission of the supported subset would not imply complete CSS compatibility.
Current partial admission uses48624 string bytes.

An explicit desktop-profile1024-rule arena is a **proposal only**: the additional
896 rules occupy14336 bytes (about four mapped pages), with no required string
pool enlargement for this fixed snapshot. Default128 rules/512 pages must stay
unchanged. Full cascade raises potential rule/node pairs from204416 to1049229;
the observed full compute took465ms on the host-only probe, not the guest.
Native work limits, URL-to-final-paint time, input/callback responsiveness,
mutation recascade, complete source order, capacity errors, peak owned pages and
kill/recovery must be demonstrated before any such storage change can ship.
No storage/cascade implementation or deployment is included in this diagnosis.

JavaScript source is lexed and fully parsed into an AST before each script's
first effect; syntax failures cannot execute a valid prefix. It supports
integer/string/boolean/null/undefined literals, variables (`let`/`const`/`var`),
lexical blocks, function declarations/expressions with captured environments,
genuine arrow functions with single/parenthesized parameters and
expression implicit returns or block bodies, per-call default parameters,
calls/parameters/return, if/else, while/for, assignments/+=/-=, postfix ++/--,
arithmetic, comparisons, strict equality, boolean short-circuiting and
string concatenation, object/array literals, ordered object spread and shorthand,
flat array declaration patterns with holes/defaults, alias-preserving property/index
reads and writes, array `length`/`push`/`pop`, and decimal literals. Integer-only
arithmetic remains checked signed 32-bit: overflow, division by zero and
nonintegral integer division are errors. Explicit decimal operands use finite
floating-point arithmetic within the same numeric range; arithmetic does not
silently introduce infinity. The explicit `NaN` value supports Set SameValueZero.
Array numeric indices are nonnegative integers below 256; sparse reads return
undefined. Arrows retain lexical closures and have no prototype; parameters must
be unique identifiers. Default parameters have their own TDZ and environment:
closures created by defaults do not capture later hoisted body bindings. Explicit
outer bindings named `arguments` can be captured; there is no implicit arguments
object, and reading an absent one fails at runtime rather than inventing a value.
Destructured/rest parameters, `this`, `super` and generators remain unsupported.
Line breaks between the parameter list and `=>` reject; parentheses remain
required when an arrow is used as a binary operand or called immediately.
The same VM, AST/binding/object/property arenas and 20,000-operation/32-depth
limits are retained.
A line break after `return` ends that return without evaluating the next line;
this uses the shared function/block parser, not general automatic semicolon insertion.
Templates support cooked text, nested interpolation and primitive conversion.
Optional chaining, nullish coalescing/assignment and conditional expressions
preserve evaluation order, short-circuit effects and real reference errors.
ASCII regular expressions use bounded non-backtracking boolean `test` and the
`i` flag; other flags, captures and the complete RegExp/string-method surface are
not claimed. Set
supports insertion-ordered add/has/delete/clear/forEach and mutation during
iteration. `new URL` implements a validated bounded HTTP(S) subset and readonly
components; credentials, IDNA/IPv6, encoded dot segments and URLSearchParams
remain unsupported. The browser supplies its actual document URL, clears it on
navigation, and retains the native HTTP/TLS origin and transport checks.

Intrinsic Promises have synchronous executors, one-shot resolution, real
adoption, deferred FIFO then/catch reactions, visible unhandled/late rejection
notices and real timer/callback checkpoints. The fixed limits are 16 Promises,
16 reaction records and 8 queued jobs, sharing existing object/property storage.
Named async functions, anonymous async function expressions and block-bodied
async arrows use two bounded resumable activations, not a general continuation
stack. Supported awaits are flat `await E;`, binding-await and return-await forms;
nested/control-flow awaits, top-level await and async default parameters reject
before effects. A synchronous prefix runs once, pending values suspend, and
runtime failures reject real Promises. Navigation retires jobs, activations,
timers, listeners and capabilities. Native media play still returns undefined
and reports actual backend state/events; it is not an always-resolved Promise.
Microtasks do not inherit a native media-play gesture.

Classic bodies now prepare lexical TDZ/function declarations and hoisted vars,
including separate default-parameter environments. Array length assignment,
general prototypes/classes, try/catch/throw, arbitrary thenable assimilation,
fetch, coercive equality, general automatic semicolon insertion and per-iteration
closure bindings remain unsupported. Budget failures remain explicit; there is
no general garbage collector or quota/stack increase.
UTF-8 string storage uses UTF-16 code-unit counts for JavaScript `length` and
numeric indexing; indexed BMP characters preserve valid spans. Requests for
lone surrogate code units explicitly fail as unsupported. Unicode string scans
consume the existing operation budget; no new string prototype or grammar is added.

This composed advanced-JS port is SOURCE/HOST-qualified, not a new native boot or
complete Apple/framework compatibility claim. Earlier guest/frame measurements
below refer to their historical source/runtime. The current module graph, readonly
live imports, DOM bubbling/cancellation, UTF-8 source retirement and native host
entry points are retained rather than replaced by the older standalone loader.
The opt-in `javascript_async_runtime_oracle_probe` runs actual external-script and
timer entries for independent Node comparisons; it is HOST-only and keeps default
engine limits.

The DOM surface is document.body/getElementById/querySelector/querySelectorAll/createElement,
element textContent/id/className/tagName/style, appendChild, onclick and
addEventListener/removeEventListener for click and the media events below.
Elements expose scoped querySelector/querySelectorAll, matches/closest,
string getAttribute/setAttribute/hasAttribute/removeAttribute and
classList.contains/add/remove/toggle (optional toggle force is boolean).
Static readonly NodeLists preserve document
order and support numeric indexing/length/forEach in the existing object/property
arenas. Selectors reuse the own CSS subset, including selector lists; unsupported
syntax and selector work exhaustion produce explicit errors, not empty matches.
Reflected id/className writes and case-insensitive attribute reads stay consistent.
Native default parsing uses 128 entries of the already mapped optional attribute
arena; desktop keeps its existing 8192-entry slice.
When a parsed element cannot fit that arena, its complete decoded attributes use
length-prefixed records in the existing bounded string pool. The tagged existing
node span adds no Node storage or eager arena. Reads and attribute selectors retain
empty values, entities and missing-value distinctions; string-pool exhaustion
remains an explicit parse error. Mutation must materialize those records into the
existing attribute arena, or fails explicitly before changing attribute values.
This preserves partial body rendering at the existing 512-node default limit
instead of truncating an attribute-heavy document in its head.
Style mutation supports the listed
properties, including camelCase backgroundColor/fontSize/borderColor.
Text replacement detaches old children; creation/append and callback execution
are actual DOM operations followed by recomputation/layout/paint. Callbacks
registered through `onclick` retain the legacy target-element argument;
listeners receive an event with target/type/currentTarget/defaultPrevented,
preventDefault and stopPropagation (legacy target-property access also remains
accepted). Native clicks bubble over a frozen bounded ancestor path; cancelling
the event or returning false from the legacy onclick handler prevents anchor
navigation. Listeners run in registration order, removed listeners are skipped
and additions wait until the next dispatch at the current target. Retained events
and detached event methods root their state in the existing 32-record budget;
currentTarget becomes null after dispatch, and exhausting live records is an
explicit error. Media events remain nonbubbling/noncancelable.
No capture/options/synthetic event constructors, `this`, innerHTML,
cookies/storage, fetch/XHR,
network/system/filesystem APIs, canvas/WebGL/WebGPU, modern frameworks or
Safari/Chromium compatibility. The host loads at most eight HTTP(S)
`link rel=stylesheet` URLs in document order with inline styles, relative to the
final redirected page URL. Each response requires 2xx and `text/css`; redirects,
TLS verification and HTTPS-to-HTTP rejection reuse the existing client.
Disabled/alternate sheets and unsupported media conditions are not applied;
empty, `all` and `screen` link/style media are supported. CSS imports
and unsupported external resources remain `EXTERNAL NOT LOADED`. Supported
`@font-face` resources use the bounded native TTF/WOFF/WOFF2 path described in
`apps/README.md` only in the explicit `web-fonts` build launched with
`--desktop-profile`. Default builds retain 512-page browsing and diagnose
disabled font loading; the rich browser rejects a launch without that profile.
Rich GUI installation/distribution must include the build-generated public
`/data/brotli-dictionary.bin` companion asset; the existing `tools/ui-assets.py
decoderdata` staging path verifies its exact length/hash. No proprietary font
is bundled. Missing resources and transport/format/budget failures retain
explicit fallback diagnostics.
Face demand excludes hidden text and descendants of `display:none`, and does
not load faces solely for collapsed ASCII whitespace. Preformatted whitespace
still requests its real face metrics. The native font corpus checks these
cases through actual resource requests, including an unused failing source.
Fonts are admitted from viewport-clipped text paints after a first layout with
currently available metrics; a newly admitted face triggers a second layout
before painting. Scrolling refreshes this bounded working set. Desktop intrinsic
cache storage follows the actual DOM count, grows for DOM mutations, and retires
on admitted navigation rather than reserving all 8192 entries for every page.
The DOM capacity and existing page limits are unchanged. Matched font design
coordinates update the private mapped face in place, avoiding large face clones
in recursive layout or row painting.
Image downloads finish before reserving their raster output, so TLS and output
mappings do not compete simultaneously for the same process reservation quota.
Font URL resolution and decoded face construction use separate non-inlined
leaves: their large temporaries are not retained while DNS/TLS runs. Use
`tools/test-layout-stack.py DISASSEMBLY --font-network` on the rich binary to
guard the retained desktop/navigation/font/DNS chain as well as recursive
layout; this static check does not replace native HTTPS and lifecycle proofs.
TLS/network privileges are never exposed to page scripts.
Runtime insertion of script/style/link resources and string-valued event-handler
attributes explicitly fail before attachment/mutation; use supported function
handlers and listeners. Video setAttribute(src) uses the existing
generation/action path; empty sources and unsupported source removal fail rather
than leaving a success-shaped stale decoder state.

Script elements retain executable type, `src` presence, `async`, `defer` and `nomodule`.
Absent/empty types and JavaScript MIME types select classic execution; JSON,
LD+JSON, import maps and other data blocks are retained but never fetched or
evaluated. Duplicate script attributes use their first value. Explicit empty
`src` is an error, not permission to execute the inline body.

The host fetches at most eight external classic scripts per navigation using the
existing HTTP(S) response buffer, final page URL resolution, status/redirect/TLS
checks and HTTPS-to-HTTP rejection. Responses require a JavaScript MIME essence
and valid UTF-8; bytes are copied unchanged into the existing bounded string
arena so AST spans and callbacks survive later fetches. Ordinary classics execute
in document order, then external deferred classics in document order; inline
`defer`/`async` have no scheduling effect. This remains a DOM-first synchronous
host, not parser-blocking browser semantics. Each script is parsed before effects.
Errors are logged with the script node and reported as `JS ERROR` or
`JS LOAD ERROR`; independent subsequent scripts still run.

Modules support side-effect and named static imports with aliases, named
let/const/function exports, flat array declarations, async function exports and
export lists. A 16-record graph cache admits
unchanged UTF-8 sources into existing AST/string storage, resolves dependencies,
instantiates module-local environments and validates the entire reachable graph
before effects. Imports are readonly live aliases; let/const/function-expression
bindings enforce TDZ, function declarations are hoisted, cycles can call those
hoisted exports and evaluated/failed modules are cached without repeating effects.
Link capacity/duplicate/missing-export errors retire fresh environments; runtime
failures preserve prior effects and roots. Module var declarations, default or
namespace imports, default exports, re-export-from and dynamic import remain
explicitly unsupported.

The native host fetches at most 16 module graph requests per navigation, requires
2xx/JavaScript MIME and validates requested/final same-origin URLs using the
existing HTTP/TLS owner. Canonical dot-segment URLs and successful redirect aliases
share one compilation/evaluation; relative dependencies use the final module URL.
Requested/final URL validation and normalization run in separate non-inlined
leaves, so their URL temporaries are not retained during module DNS/TLS requests.
`tools/test-layout-stack.py DISASSEMBLY --module-network` guards the complete
desktop/navigation/module-fetch/DNS frame chain without raising the 64 KiB
stack. The native script corpus also exercises real redirects and origin errors.
Bare specifiers, URL fragments and cross-origin modules requiring CORS fail
explicitly. Modules execute in the existing deferred document-order phase;
nomodule classics are skipped. Asynchronous module/classic scheduling remains
unsupported, and modules are never executed as classics.
These capabilities do not execute Apple's complete actual bundles.
Navigation resets all retained script bindings/callbacks without changing the
32-depth, 64 KiB stack or default 512-frame quota.

`tools/js-engine-native.py` verifies external/deferred order through framebuffer
text, a real PS/2 callback from external source after later fetches, navigation
callback retirement, data/async request exclusion, and MIME/status/UTF-8/
syntax/string/request-capacity errors without prefix effects. Private native
128 MiB guests passed the earlier 34-frame fixture sequentially with 2 and 4 CPUs,
each peaking at 368/512 owned frames without a desktop quota. Free-page counts
before/after F10 exit were exactly 28361/28361 and 28329/28329 respectively.
The existing 32-depth recursion test passed on both;
In that earlier runtime, `eval_inner` had 152 bytes of local allocation plus 48 saved-register
bytes (208 including the return address), not a large recursive scratch frame.
The extended fixture also exercises real static module fetch/cache/order,
delegated menu opening/closing, live-import gallery next/previous with visible
64x20 colored slide recascade, cancelled anchors, legacy onclick DOM identity,
missing-export no-effects linking, cyclic function exports, navigation reset and
cross-origin/fragment rejection before fetch. Evidence is in
`build/web-js-evidence/js-2-s5pua68r` and `js-4-ipaewdok`; these are private HTTP
fixtures, not live Apple/TLS or combined-font fit proofs. The verified native ELF
has 279 rounded LOAD pages; isolated dispatch/class/DOM/attribute helper frames
including return are 384/1248/224/1200 bytes, not scratch in every recursive eval.
The arrow unit extends the runner to 40 frames, including arrow-driven module
menus/galleries, nested lexical closures, deferred timers, legacy onclick
cancellation, recursion and navigation reset. Its 160 serial host cases pass;
the extended native run passed sequentially on 2 and 4 CPUs, both peaking at
370/512 owned frames and reclaiming exactly 28361/28361 and 28329/28329 free pages.
Evidence is in `build/web-arrow-evidence/js-2-i542dond` and `js-4-61irxhjf`;
the captured stripped ELFs are byte-identical with SHA256
`65b298954ceeab604e1a7e58ce03f909c4fd3748bdf50c29e759737192be6844`.
These are private HTTP proofs, not live Apple/TLS or combined-font fit evidence.
The native build has 281 rounded LOAD pages versus 280 after the compact-attribute fix, with unchanged
RW/BSS and `eval_inner`208-byte frame. Parser arrow/expression/statement frames
including return are 128/112/96 bytes, without recursive AST scratch.

The native Browser now pumps the existing bounded VM event loop after terminal
DSR replies are flushed and before repaint. Real monotonic time is synchronized
before classic/module execution and input callbacks as well as each pump, so
relative timers do not fire against stale entry time. Only ready callbacks trigger
recascade/link/image refresh and visible-window invalidation; address editing keeps
its prompt. Newly scheduled callbacks wait for the next turn. Callback failures
retain prior effects and roots, repaint partial changes and expose diagnostics;
clock failures are explicit. The unchanged 32-bit VM millisecond clock rejects
out-of-range or backward native time instead of wrapping or faking success.
Navigation resets pending callbacks before the next document executes.
The native pump/tick frames are 160/2176 bytes including return; the Browser tick
is not recursive and its URL scratch does not enter each evaluator frame.

The own parser also exposes a non-executing source check with first-rejected byte
offset and speculative AST count. Successful and failed checks retire their
temporary AST nodes and preserve existing callback roots. Raw script
`textContent` reads retain their original source span, including large JSON data,
without the 1024-byte aggregated-display-text scratch copy; subsequent string
scans still enforce the existing 20,000-operation budget.

The earlier classic-mode checker produced these **host-only grammar diagnostics**;
these checks are neither module linking nor guest execution. A 1 MiB host probe
pool separates grammar failures from the unchanged 98304-byte guest source pool.

| Source | Bytes | First own-grammar rejection |
| --- | ---: | --- |
| `head.built.js` | 6740 | `class`, byte 28, 2 speculative AST nodes |
| `endless-entertainment-gallery.built.js` | 157299 | arrow-function parameter expression, byte 2, 0 AST nodes |
| `inline-media.built.js` | 7518 | `import`, byte 0, 0 AST nodes |
| `main.built.js` | 90784 | `import`, byte 0, 0 AST nodes |
| `homepage.built.js` | 2280 | `import`, byte 0, 0 AST nodes |

The current module-mode host probe parses those named/side-effect imports and
then stops at actual remaining features in the same unchanged bytes:

| Source | Bytes | Current module-mode rejection |
| --- | ---: | --- |
| `endless-entertainment-gallery.built.js` | 157299 | module `var` policy inside the now-parsed arrow, byte 6, 0 AST nodes |
| `inline-media.built.js` | 7518 | class expression after imports, byte 317, 18 AST nodes |
| `main.built.js` | 90784 | class declaration after imports, byte 214, 14 AST nodes |
| `homepage.built.js` | 2280 | regular-expression literal after imports, byte 148, 5 AST nodes |

This is a 1 MiB host-only compile probe, not linking or guest execution. Run the
existing ignored `javascript_source_fit_probe` with an explicit unchanged
`MINIK_JS_SOURCE` and `MINIK_JS_MODULE=1`. Classes/inheritance/prototypes, lexical
`this`-dependent arrows, regular expressions, collections and further DOM/media APIs remain needed;
module admission alone is not full Apple or framework compatibility.

The first gallery module alone exceeds the default source pool by 58995 bytes.
Its bundle has no static ES imports, so import/export support alone cannot
activate it. The other three entry modules import seven distinct same-origin
dependencies, all captured unchanged with HTTP 200 and hashes: 10503 additional
bytes, 268384 bytes including the four module entries. All twelve original
external script entries plus these dependencies total 1126812 bytes, already
78236 above 1 MiB in cumulative captured/transferred source, **not** a lower bound on
simultaneous live storage. Newly fetched external classics that fail parsing
retire their fresh string copy after speculative AST retirement; HTML/raw data,
previous script roots and parsed sources with runtime errors remain intact.
Successful parsed sources still remain until navigation under the existing
conservative lifetime policy. The capture is not a claim that the guest fetched
or executed every resource. The 466535-byte analytics classic also exceeds the unchanged buffered
HTTP body limit of 262144 bytes.

The source-retirement follow-up passed the extended 20-case native fixture on
private sequential 2/4 CPU guests: three 40000-byte malformed sources followed
by a 20000-byte valid source and real callback pixels, plus runtime-error
callback retention after failed-source reuse. Both peaked at 484/512 owned frames;
exact before/after-exit free pages were 28361/28361 and 28329/28329. Evidence is
under `build/apple-js-retirement-evidence`. Host regression cases additionally
preserve source on a runtime `Syntax` error and reject AST/UTF-8/storage admission
failures without disturbing earlier HTML spans or callback roots.

Genuine execution still requires isolated strict module environments, import
resolution/live bindings/TDZ, class construction/inheritance/prototypes, lexical
`this`-dependent arrow functions, destructuring/templates/optional chains, exceptions, collections,
and the actual DOM/event/media APIs. No source is rewritten or treated as classic
to bypass those barriers; no additional AST/depth/global quotas are introduced.
The graph/hash/fit artifacts are in the isolated worktree's
`build/apple-js-graph` and `build/apple-js-evidence/module-fit.json`. Reproduce a
grammar check explicitly with `MINIK_JS_SOURCE=/path/to/unchanged.js cargo test
--offline -p minik-apps --lib javascript_source_fit_probe -- --ignored --nocapture`.

External CSS is scanned from the existing bounded response buffer, copying only
admitted selectors/declarations into the existing shared arena. It is not a new
unbounded stylesheet heap. Rule/string exhaustion, MIME/status/encoding failures
and request limits retain admitted rules and display `CSS ERROR` plus
`STYLES OK ... FAIL ...`; they never claim the whole sheet was loaded.
Loading remains synchronous, including stylesheet requests.
The host parses markup without eagerly compiling style blocks, then compiles
all styles in document order. Invalid/exhausted inline CSS cannot truncate the
DOM or prevent otherwise supported scripts from running; failures remain visible.

### Shipping CSS/UTF-8 repair evidence

The isolated repair starts from `eb1629f372afc65383cdbd481b9820f23eb1ba37`,
not the separate later JS/Promise/async branch. Unchanged public
`https://www.engineergame.com/` reference bytes are 70151-byte HTML
(SHA256 `d2e48943052d62556fe6ff1d60240834326d9489fc4cc4c1a6272b9c88d6e23d`)
and 174741-byte `/web/assets/site-BOSYSq0Q.css`
(`e8ea8097b62a21db1d23d0f21ecb6d0b9590ca0dd07192d7afd4bdaf5876f90a`).
They were fetched with curl redirects/default user agent and response headers,
then served unchanged by the private native fixture; these are guest QEMU
framebuffer captures, not a host browser rendition.

The reference needs exactly 1597 parsed nodes. Default mode still visibly
truncates at512; desktop-profile mode fits the DOM and uses886 paints without
enlarging the2048 paint budget. Native before/after captures show real stylesheet
colors/hidden menus, backgrounds and Spanish glyphs, but the128-rule limit,
unsupported JS and64-link limit remain explicit. Flex/grid, responsive rules,
images/gradients and web fonts still prevent full site equivalence; this is
not an Adobe rendering claim.

`tools/css-browser-native.py` covers native2/4 CPUs,1280x800 and actual
2560x1600 `--scale 2`, stylesheet order/relative redirects, MIME/404 errors,
Latin glyph pixels, normal exit and kill during a pending stylesheet followed
by recovery and exact page reclamation. Physical keys wait for actual repaint
acknowledgements; this is not an unthrottled keyboard-throughput claim.
Private evidence belongs in `build/css-evidence`, never a live VM image.
Both CPU counts admit the final ELF within the unchanged limits:

| Mode | Ready owned pages | Maximum sampled owned pages | Per-process cap |
| --- | ---: | ---: | ---: |
| Default1280x800 | 438 | 488 | 512 |
| Desktop profile1280x800 | 498 | 555 | 2048 |
| Desktop profile2560x1600, native scale2 | 575 | 631 | 2048 |

These are snapshot maxima, not a measured transient global peak. Native public
HTTPS also returned200 with the existing trust roots, without rewriting the
request or bypassing origin policy. The final ELF has888069 text/rodata bytes,
3016 data bytes and534976 BSS bytes. Page-rounded LOAD ownership is
116 executable +102 read-only +132 read/write pages, versus112+96+132
in the release baseline; BSS does not grow.
Disassembled prologue allocations including callee-saved pushes but excluding
the caller's return address are424 bytes for `layout_node`,312 for `css_value`,
552 for `compute_node` and200 for `eval_inner`. Native32-depth JS failures and
subsequent cleanup/recovery remain tested on2/4 CPUs; no stack limit is raised.

To run the matching profile proof, provide the frozen reference files and
private ISO there, then use:

```sh
python3 tools/css-browser-native.py --iso build/css-evidence/proof.iso \
  --binary target/x86_64-unknown-none/release/minikwm \
  --snapshot build/css-evidence --evidence build/css-evidence \
  --cpus 2 --profile --scale 2 --phase after
```

Deploying requires rebuilding/installing this release-based ELF; scale2
additionally needs the existing disk `mono-large.bin`/`inter-gray-32.bin` resources
and explicit desktop profile. No running VM, production disk, website or
later JS branch is updated by these proofs.

`setTimeout(function, nonnegative_integer_ms)`/`clearTimeout` and
`requestAnimationFrame`/`cancelAnimationFrame` are actual bounded callback
queues, not immediate calls. Native code must call `Vm::pump` with monotonic
milliseconds regularly; each turn shares one operation budget and newly
scheduled callbacks wait for another turn. RAF callbacks receive the native
timestamp, with a minimum 16ms scheduling delay, not a guaranteed display rate.
String timers and extra timer arguments are unsupported. Navigation reset
cancels pending callbacks and retires document/source generations.

The one-player media bridge provides `src`/`currentSrc`, `load`/`play`/`pause`,
seek via `currentTime`, volume/mute actions, controls and actual backend
`duration`/`paused`/`ended`/`readyState`/`error.code`. Time is decimal seconds with
millisecond precision; submillisecond seeks and volume finer than 1/1000 fail
explicitly rather than truncate. Unknown duration is undefined. State setters
enqueue native actions; time/volume/playing state change only on backend
snapshots. Play requires native user activation. `play()` returns **undefined
in this subset**, not a Promise: `.then`/await/Promise APIs remain unsupported.
Native completions queue loadedmetadata/play/pause/timeupdate/ended/error;
no decoder, sound, network request or successful playback is invented by JS.
The media backend and browser adapter must dispatch actions and render frames
for `apps/examples/media.html` (serve beside a supported `clip.mpg`) to play.
The host must copy/resolve/validate source spans before dispatch; an untrusted
remote page must never authorize local-file reads. Reset/load/source replacement
invalidate old completion generations. Native frame/control composition and
codec/adaptive/audio capabilities are separate from this engine contract.

Each script/event has 20,000 interpreter operations and 32 parser/execution
nesting levels, with 2048 AST nodes, 128 bindings, 128 persistent scope records
and 1024-byte intermediate strings, plus 64 objects, 256 shared properties,
16 timers, 32 listeners, 32 queued media events and 16 host media actions.
Additional arenas are caller-mapped, not large VM stack copies or global BSS.
AST/objects/properties/string arena persist
until navigation so closures remain valid; repeated mutations/calls can exhaust
them and report an error. Call-local bindings/scopes are reclaimed only when
no retained closure or DOM callback references them; escaped closures remain
valid. There is no general garbage collector. Parse/runtime/API
errors and exhausted budgets stop execution and appear as `JS ERROR` in the
actual framebuffer; earlier runtime effects are retained, not rolled back.
Text-only content replacements reuse the existing leaf node, so ordinary
timeupdate labels do not allocate a new DOM node on every frame.

`Engine::layout(width, Metrics::fixed(advance, height))` accepts legacy shared
`fn(u16)->i32` metrics; optional `fonts: Some(&dyn TextMetrics)` supplies matched
Unicode advances and line metrics at 1/64 CSS-pixel font sizes. Paint records expose pixel bounds, color, string
span, requested font size and interactive node. The adapter derives its viewport
from `Rect` and clips both horizontal scanline and vertical viewport; scrolling
and hit testing use the same document-pixel coordinates. The integrated adapter
uses the same font catalog for layout and genuine grayscale outline painting.
Unsupported/unavailable faces use the diagnosed mono/Latin bitmap.
This does not establish identical shaping, hinting or full site typography.
`Browser::viewport(Rect)`
is called before first load and whenever width or height changes, including
maximize/restore and F11. The title is 40px; URL entry starts at window+48px,
page content at window+76px, with 78px reserved below the viewport.

Large desktop/grid initialization is kept in non-inlined helpers so its
temporary stack storage is not reserved throughout nested HTTP/TLS calls on
the existing 64 KiB user stack. Terminal grid storage and behavior are unchanged.
All large DOM/paint/AST/string arrays are initialized directly in process-owned
page arenas, not as nested stack temporaries. Browser storage and the reused HTTP client allocate fixed process-owned
pages once and reuse them across navigation. Existing process exit/fault/kill
reclamation retires those pages and the original display lease; no new kernel
calls, networking/TLS implementation, virtual-console membership or lifecycle
rules are introduced.
Resolved URLs are not duplicated in a 64x1100-byte arena: activation resolves
the original DOM href with the existing URL helper, saving 18 owned pages.
String-literal/intermediate/style scratch is kept in non-inlined helpers; the
native recursive evaluation frame was reduced from 1144 to 232 bytes after a
real 64 KiB-stack recursion failure. The fixed 32-level guard now reports an
error in native pixels without terminating the process. No stack/quota increase
was made.

### Offline native browser proof

Use the cached image, a separate ISO and new private disks only:

```sh
docker run --rm --pull=never --network none -e CARGO_BUILD_JOBS=2 \
  -v "$PWD:/work" minik-storage-dev bash -c '
    cargo test --offline -p minik-apps --lib &&
    python3 tools/test-tls-roots.py &&
    python3 tools/test-browser-text.py &&
    python3 tools/test-graphical-console.py &&
    python3 tools/test-shell-terminal.py &&
    make -j2 image ISO_ROOT=build/browser-iso ISO=build/browser.iso &&
    CARGO_TARGET_X86_64_UNKNOWN_NONE_RUSTFLAGS="-C link-arg=-Tuser/linker.ld -C relocation-model=static -C code-model=small -C no-redzone=yes" \
      cargo build --offline --release --target x86_64-unknown-none \
        -p minik-apps --bin minikwm --examples &&
    python3 tools/graphical-browser.py --iso build/browser.iso \
      --out target/x86_64-unknown-none/release \
      --evidence build/browser-evidence --cpus 2 --tls-test
  '
```

Repeat with `--cpus 4`. The fixture uses actual HTTP/TLS sockets inside the
externally disconnected container and QEMU's RTL8139/user networking.
`--tls-test` generates a disposable CA in this checkout, appends it to the
complete pinned production roots (never substitutes a smaller trust bundle),
builds a **separate**
test-trust ISO/app under `build/browser-tls*` and `target/browser-tls`, and checks
that the original ISO's hash is unchanged. Test trust is never production trust.
All URL/link/back/scroll actions are genuine QMP-to-i8042 PS/2 events.
The harness compares exact font pixels and highlight colors in unmodified QEMU
framebuffer captures, not merely UART trace markers; checks server request
paths, focus isolation, reload/refetch, actual 404 bodies, malformed/truncated
and oversized responses, unsupported encoding/type/URL, redirect loops,
DOM/link/history caps, TLS expiry and downgrade rejection, slow
loading, back viewport restoration, kill/reopen and exact free-page/process recovery. `format.log`,
`serial.log`, `requests.json`, `evidence.json`, packet capture and PPM/PNG
screenshots remain under the reported private evidence directories.
The current harness dispatches to `tools/native_engine.py` and additionally
proves nested CSS background/border pixels, per-property specificity, JavaScript
arithmetic/functions/loops, DOM creation, keyboard and mouse callback text/style
mutation pixels, malformed-source nonexecution and infinite-loop diagnostics.
`tools/js-engine-native.py` additionally checks object/array/decimal text pixels,
real PS/2 array mutation, the unchanged 32-depth error on a 64 KiB native stack,
malformed object syntax before any effects, and exact process page reclamation,
on isolated 2/4-CPU disks. This is a JS proof, not a decoder/playback certificate.

For the owned-worker layer, build `minikwm` and `--example browser-request`
with the intended feature set, then run:

```sh
python3 tools/test-request-control.py
python3 tools/test-http-request.py
python3 tools/browser-responsiveness.py --iso build/browser-private.iso \
  --binary target/x86_64-unknown-none/release/minikwm \
  --probe target/x86_64-unknown-none/release/examples/browser-request \
  --evidence build/responsiveness-proof --cpus 2
```

Run inside the same offline cached container and repeat with `--cpus 4`.
The rich `web-fonts,messages-async` build uses its existing explicit
`--desktop-profile`; `--default-profile` tests a non-web-fonts ELF at the
unchanged 512-page cap. `--tls` requires a separately built test-trust ELF
using `MINIK_TLS_TEST_CA=.../ca.pem` from `tools/tls.py`'s disposable fixtures;
never distribute that ELF as production trust.
The proof checks actual malformed/premature-EOF responses, trickling headers,
drag/focus, Escape, queued replacement, slow CSS, the aggregate deadline,
reload, PageDown/PageUp, process close, and browser-only close/reopen without
restarting the WM. A native `browser-request --memory` emits each observation
in one write, avoiding interleaved shell/job prompts inside numeric fields.
It compares exact loading/error glyphs, CSS pixels and real server requests,
and requires identical free-page counts after worker/window/process retirement.
Its frame and input timings include QMP and screenshot overhead; they are not
kernel latency guarantees.

The combined base `2ad6e7d1f3621bdb31d9f0f2b0b933f90b6ab2fe`, built with
`messages-async` but without `web-fonts`, also rejects the tested TLS connection
at 512 pages with `TLS arena page budget`, before any HTTP request. This was
reproduced on its unmodified source and is not solved by the receive-polling
change. A rich-profile HTTPS success must not be presented as a default-profile
HTTPS success, nor may limits be silently increased to hide that distinction.
Optional `--live-document --live-browser` performs public network requests;
use only with explicit authorization for the URL and its referenced resources.
It diagnoses `https://www.engineergame.com`, not general website compatibility.

At base `2b1947bdfe6b28e91313259744e4532fb074466e`, the completed own-engine
layer measured **405/512 owned pages, 107 pages headroom**, in both ready and
HTTP/TLS-loaded/layout states, using syscall **193** for the actual MinikWM PID.
Syscall 195 is aggregate memory and must not be reported as per-process quota.
The adapter logs PID, source=193, current/peak observed owned pages and headroom.
Native 2/4-CPU 128 MiB proofs include exact free-page recovery; the 4-CPU
complete-roots+test-CA TLS proof recovered 28327 -> 28327 free pages.
These are this isolated layer's measurements, not proof that a later combined
UI/font/wallpaper layer fits; measure that executable separately.

The legacy `tools/graphical-browser.py` assertions describe the pre-redesign
geometry. For this UI layer, `tools/native-browser-polish.py` supplements it
with exact legacy glyph pixels at the new client origin, real HTTP redirects,
link following, title dragging, red-control exit and exact resource recovery.
It does not replace the full HTTP/TLS transport test suite or claim CSS/JS proof.
Existing `tools/minikwm.py`, `tools/graphical-terminal.py`, `tools/network.py`
and `tools/commands.py` remain applicable regressions; set
`MINIK_TEST_ISO=build/browser.iso` for the last two and pass the private ISO
explicitly to the first two. This proof does not require, download or substitute
Vim. It never opens the original data disk or a running user's VM.

## Native graphical terminal

This section records the original ASCII terminal proof. The modern builtin
Terminal's history, PTY integration and bounded Unicode/RGB extensions are
documented under [the modern integration gate](#modern-terminal-and-native-tmux-integration-gate).

Run `/data/minikwm term` as root on the private disk. The third window becomes
an **80-column, 24-row** ASCII terminal using a grayscale monospace font at 10x20
cell pitch. It launches the real `/bin/sh`; builtins, pipelines, child programs,
stdin/stdout/stderr and filesystem operations execute in the guest. Click or
F6 changes focus; only the focused terminal receives text, Tab, Escape, arrows,
Home/End, Insert/Delete, PageUp/PageDown and Ctrl-letter input. Shift and Caps
Lock use a US set-1 layout. F10 closes the desktop from any focus. Mouse/title
dragging remains available; arrows move windows only outside terminal focus.
Exit status is shown in the desktop footer; F10 still closes after shell exit.
Detected PS/2 loss resets modifier/drag state and reports the loss.

ANSI support includes cursor positioning/movement, erase display/line,
insert/delete/erase characters, insert/delete lines, scroll regions,
save/restore cursor, basic 16-color SGR, cursor visibility, autowrap and
`?1049` alternate-screen switching. `CSI 6 n` returns the **actual grid cursor**
and `CSI 5 n` reports readiness; the existing editors' move-to-edge/DSR size
discovery receives 24x80, not a fabricated host terminal response. Scroll
discards the oldest visible row: there is no history/scrollback or resize.
The parser persists across output chunks, caps parameters at 16 and values at
9999, and never grows an escape-string buffer. Unsupported sequences and
non-ASCII bytes are counted and reported in the footer/serial diagnostic.
There is no UTF-8 font, full xterm/DEC compatibility, extended colors, origin
mode, application keypad, bracketed paste, OSC effects or terminal mouse input.
Underline/dim and other unsupported SGR attributes are not rendered.

The following are historical checkpoints, not acceptance of the current
combined cut; see its Nano initialization failure above.
`/data/nano /data/note.txt` is genuine upstream native nano, not a simulated
editor: PS/2 typing, Ctrl-O/Enter save, Ctrl-X exit and subsequent `cat` are
verified on a private guest disk. Genuine upstream Vim 9.1.0000 also runs with
`/data/vim -u NONE -i NONE -T ansi /data/vim-note.txt`: native PS/2 insert,
Escape, `:wq`, actual framebuffer glyphs and exact saved file bytes were
verified on the four-CPU merged kernel. This is the minimal ASCII port, not
complete Vim/xterm compatibility. See [Vim's existing contract](../user/editors/VIM-README.md).

The transport is a single process-scoped virtual console, **not a Unix PTY**.
The WM remains on UART; its shell and descendants inherit virtual-console
membership. The new shell gets fresh console stdin/stdout/stderr, independent
of the master's redirected descriptors; subsequent normal spawns retain their
original descriptor-inheritance rules. Only console descriptors are redirected; pipe/file descriptors
retain their original semantics, including redirections and pipelines.
Original `WRITE`, `READ_KEY`, descriptor APIs and native C terminal calls
therefore work without rebuilding old executables. Raw/cooked input,
foreground controller transfer, Ctrl-D and cooked all-stage Ctrl-C use the
existing native shell machinery, with separate virtual controller/input state.
No UART bytes are fed to the graphical shell, and no guest output is invented.
`--trace` optionally mirrors **already captured** terminal bytes to UART solely
for evidence; ordinary terminal mode does not mirror them.

### Additive virtual-console calls

The original ABI is unchanged. Display 245..248 remains as documented above;
249..254 remains reserved. Memory 235..238 is implemented independently and
239..244 remains reserved. New calls use `int 0x80` with existing errors:

| Number | Call | Arguments and result |
|---|---|---|
| 255 | `GRAPHICAL_CONSOLE_OPEN` | All arguments zero; root/no-jail/nonmember master acquires the single slot and spawns `/bin/sh`, returns its real PID; busy/error leaves no published lease |
| 256 | `GRAPHICAL_CONSOLE_INPUT` | RDI readable bytes, RSI length 1..4096, RDX/R10 zero; owner/root/no-jail only; returns actual accepted count, `WOULD_BLOCK` when full |
| 257 | `GRAPHICAL_CONSOLE_OUTPUT` | RDI writable bytes, RSI length 1..4096, RDX/R10 zero; owner/root/no-jail only; returns actual drained count, zero when empty |
| 258 | `GRAPHICAL_CONSOLE_CLOSE` | All arguments zero; owner only, including after dropping root; cancels every attached descendant, cooperatively drains kernel I/O and waits for complete process/task/frame/descriptor reclamation, then releases the slot |

Input/output each have a fixed 4096-byte kernel ring; cooked line/typeahead
bounds remain 256 bytes each. Full output backpressures actual guest writes;
cooked echo reserves output capacity rather than dropping bytes. User copies
are validated before consuming/outputting data. The user master has a bounded
4096-byte pending-input/reply buffer and handles partial writes; overflow is an
explicit error with cleanup, not a silent truncation. Grid/alternate screen and
scanline buffers use fixed stack storage, not an unbounded GUI heap.
Generated DSR replies are submitted before synchronous framebuffer repainting,
with the same FIFO order and partial-write/backpressure handling as keyboard input.
Owner exit, fault, kill, identity drop and jail entry initiate the same safe
descendant retirement, including children published while a spawn drains.
The original serial controller is untouched. CPU/IRQ behavior and all existing
memory/process/task/I/O budgets remain unchanged.

### Focused native evidence

From this checkout, using the cached offline toolchain and private ISO/disks:

```sh
docker run --rm --pull=never --network none -e CARGO_BUILD_JOBS=2 \
  -v "$PWD:/work" minik-storage-dev bash -c '
    cargo test --offline -p minik-apps --lib &&
    python3 tools/test-graphical-console.py &&
    python3 tools/test-shell-terminal.py &&
    make -j2 image ISO_ROOT=build/terminal-iso ISO=build/terminal.iso &&
    make -j2 optional-apps &&
    CARGO_TARGET_X86_64_UNKNOWN_NONE_RUSTFLAGS="-C link-arg=-Tuser/linker.ld -C relocation-model=static -C code-model=small -C no-redzone=yes" \
      cargo build --offline --release --target x86_64-unknown-none -p minik-apps --examples &&
    make -j2 c-editors &&
    python3 tools/graphical-terminal.py --iso build/terminal.iso \
      --out target/x86_64-unknown-none/release --evidence build/terminal-evidence \
      --cpus 2 --nano target/x86_64-unknown-none/release/nano
  '
```

Repeat the final proof with `--cpus 4`. The harness creates new blank/formatted
and upgraded disks, uses actual QMP/PS2 events and captures unmodified QEMU
framebuffer screenshots. It compares every glyph pixel of a child program's
output against the real framebuffer, verifies focus isolation, native nano
edit/save/readback, terminal dragging, raw/cooked input/cancel, shell exit,
blocked-reader forced close, nested infinite output cancellation, master
authorization, fault/exit/identity retirement, reacquisition and **exact**
original free-page recovery. `format.log`, `serial.log`, `evidence.json` and
PPM/PNG screenshots remain in the reported `build/terminal-evidence/terminal-*`
directory. It never opens `build/minik-data.img` or any running user VM.

When the pinned Vim artifact is available from the existing Vim build, add
`--vim build/vim/dist/vim` to the final proof. It installs that genuine ELF on
the new private disk, independently edits `/data/vim-note.txt`, compares the
rendered `Xalpha` row pixel by pixel, saves/quits and checks exact native
Python file readback. `02-vim-edit.png` and `vim_edit_save` in `evidence.json`
record that optional proof; no Vim binary is silently substituted or downloaded.

## Next desktop layers

Hidden windows do not receive application keyboard commands. Global desktop,
menu, launcher, focus and fullscreen shortcuts remain available; explicitly
opening an application from the Dock or a menu restores its window before
dispatch. `tools/desktop-apps.py --hidden-keys` checks that hidden Files cannot
confirm a Trash move, then exercises visible confirmation, Trash navigation and
restore after actual Dock reopening, with inode/data and resource checks.

Asynchronous browser loading remains follow-up work: synchronous HTTP/TLS can
still block desktop input. Files, Settings, Games, Mail drafts and the launcher
are implemented above; live Mail requires provider configuration and consent.
No mail account, API credentials, proprietary agent implementation or automatic
command execution is supplied by this desktop.

## Default Browser memory budget

Browser HTTP, engine, JavaScript and history capacities share one typed
`VM_RESERVE` arena instead of separately page-rounded allocations. The kernel
provides zero-filled demand pages for byte buffers; enum-containing arrays are
initialized individually in place before borrowing them. This avoids both large
stack temporaries and eagerly charging unused HTTP body capacity. Capacities,
the default 512-page process quota and the 64 KiB stack are unchanged.

The first frozen launcher/own-engine default-profile HTTP redirect and hyperlink
proof measured 421, 422 and 422 owned frames through syscall 193/top, with
90 pages remaining and exact free-page restoration on exit. This is a measured
fixture workload, not a guarantee that every maximum-capacity document fits.
The separately requested `--desktop-profile` remains explicit; it is not used
to make the default-budget proof pass.

## Modern Terminal and native tmux integration gate

The builtin Terminal stays in the modern desktop (Meta+8), without an external
MGUI application or registry replacement. Keyboard delivery requires its window
to be visible and focused. Native `CSI ? 1 h/l` output selects application/normal
cursor input: arrows and Home/End become SS3/CSI respectively; PageUp/PageDown
and other keys keep their existing behavior. This is not full xterm support.

`tools/desktop-tmux.py` is the composed-runtime gate, not evidence that a
pre-PTY kernel supports tmux. Supply the frozen **modern** Console/PTY/session
kernel ISO, the matching rich desktop host, genuine tmux 3.5a ELF and compiled
`xterm` terminfo entry. Do not substitute historical release artifacts:

```sh
python3 tools/desktop-tmux.py \
  --iso build/modern-pty.iso \
  --host target/terminal-modern/x86_64-unknown-none/release/minikwm \
  --tmux build/tmux/native/tmux/tmux \
  --terminfo build/tmux/terminfo-native/x/xterm \
  --runtime-revision "$FROZEN_MODERN_RUNTIME_SHA" \
  --evidence build/modern-terminal-proof --cpus 2
```

Run inside the existing ARM-native `minik-storage-dev` image with
`--pull=never --network none`, and repeat with `--cpus 4`. The host build uses
`--features web-fonts,messages-async` and the existing user linker flags.
`--scale 2` additionally stages the existing large fonts and requires a genuine
2560x1600 framebuffer ISO; the default requires 1280x800. `--boot-menu` is only
for an ISO which actually waits for a boot choice.

The gate provisions new private disks, checks physical nested-shell identity,
input/output and exit before launching the desktop, then starts the real
Terminal through PS/2 Meta+8. All tmux commands and Ctrl-B/detach interactions
use actual PS/2 input. It checks hidden-terminal keyboard isolation with Meta+D
and actual command output after Meta+8 reopening, and requires pixel-exact output
from interactive cooked `cat`, Ctrl-D exit and Ctrl-C cancellation, bounded
40-line output with PageUp/PageDown history, and both genuine tmux panes,
the guest tmux client's measured 80x24 PTY geometry, two detach cycles,
reattachment to the surviving server, explicit server shutdown and shell exit,
and exact original free-page/process recovery. Input hashes, private disk
hashes, unsupported-ANSI count, serial logs and real QEMU PPM/PNG screenshots
are recorded; `results.json` is written only after every check succeeds.
Native titlebar dragging must preserve actual shell output at its translated
framebuffer origin.
No existing disk, user VM, publisher key or authentication setting is modified.

The status checks use native `source` scripts, which stop on a nonzero child
exit before a continuation marker. Minik's shell does not implement POSIX `$?`;
the oracle does not pretend otherwise. Pane pixels are awaited with a bounded
deadline instead of assuming tmux has completed terminal discovery after a
fixed sleep. Raw serial logs are preserved; only known host repaint/widget
diagnostics are removed from mirrored-output comparisons.

The graphical renderer incrementally decodes the bounded UTF-8 symbol set
`─│┌┐└┘├┤┬┴┼·«»`, preserving one terminal cell per supported symbol across
fragmented output, scrolling and alternate screens. Box strokes join adjacent
10x20 cells at both native scales; the dot uses the existing grayscale atlas.
SGR `38;2;r;g;b` and `48;2;r;g;b` retain actual 24-bit colors per cell, including
true black, inverse video and `39`/`49` theme-default restoration. Bold still
brightens indexed colors, not RGB channels. Invalid/incomplete RGB groups are
reported without applying their components as unrelated SGR attributes.

The shared physical Console keeps its indexed ASCII `Grid`; only the graphical
host selects `RgbGrid`. Packed seven-byte RGB cells and their bounded history
are initialized directly in an owned mapping, avoiding large temporary grid
copies on the unchanged 64KiB stack. No kernel/SH source, ABI, quota or upstream
TUI implementation is replaced.

Other Unicode scalars and malformed UTF-8 remain explicitly unsupported; this
is not general Unicode text shaping. The counter also continues to report,
rather than fabricate support for, keypad mode
`ESC =/>`, cursor blinking mode 12, mouse modes 1000/1002/1003/1005/1006,
focus mode 1004, bracketed paste 2004, extended key mode 7727, DA/version
queries, OSC 10/11 palette queries and window save/restore requests. Genuine
pane text, cursor navigation and detach/reattach do not imply those capabilities
or general xterm/POSIX compatibility.

The complete gate passed without exclusions on runtime
`a08be9a7fd8a156c150ac5aface8c7dbbfb5abb9`, including its isolated foreground-job
PTY proxy, final pending-input drain correction, explicit child status reporting
and the 307/308 ABI correction. Both 2- and 4-CPU runs used genuine
1280x800 pixels, 128 MiB RAM, tmux 3.5a and the modern rich host. They verified
physical UID/GID 1000 nested-shell input/output and root restoration, hidden
keyboard isolation, cooked child input/output and EOF, Ctrl-C status 130 with
the parent shell surviving, scrolling/history, two actual detach/reattach
cycles returning zero, server shutdown, window dragging, shell exit and exact
resource restoration.

| CPUs | Original and final free pages | Original and final processes |
|---|---:|---:|
| 2 | 27799 | 3 |
| 4 | 27767 | 3 |

After the RGB/symbol extension, the unchanged oracle passed again without
exclusions. Artifacts are
`build/terminal-modern-herdr-color-2/desktop-tmux-2-1-jf5dthp3` and
`build/terminal-modern-herdr-color-4/desktop-tmux-4-1-gzyhj_ij`: `results.json`,
`serial.log`, `format.log` and unmodified QEMU PPM/lossless PNG screenshots.
Each run measured actual tmux client geometry 80x24, pane text at columns 0
and 41, and 80 unsupported ANSI/byte events (the limitations above remain).
The ISO SHA256 is
`c3816ca44fa1bb9ce08c9c6c4f0cb66c8d889f85c745c57c01239c9e6abeb549`;
the genuine tmux ELF SHA256 is
`a5d0ea0e02dd5d6000f74342c59890382e9e0c0c29542c35a8ae8d6f6231ce92`.
These are isolated composed-gate results, not a claim that ROOT has been
updated or that another owner's Linux/Console compatibility suite has passed.

### Original Herdr TUI in the graphical Terminal

The actual original Herdr TUI v2 and its native launcher run through this
Terminal's PS/2 input and genuine PTYs on the same isolated a08 runtime.
The 2-CPU/128MiB proof copies the owner's seed, verifies both installed ELF
hashes against the supplied payloads and never writes the original seed.
It uses the original commands/configuration in `ports/herdr-native/README.md`
from the Herdr integration worktree, not a host client or replacement UI:

```text
write /tmp/herdr-config onboarding=false
export HERDR_CONFIG_PATH=/tmp/herdr-config
export SHELL=/bin/sh
export XDG_CONFIG_HOME=/tmp/tui-private
control profile light /data/tui-terminal /data/herdr-tui --session minik-live
```

Real shell scripts expand and echo `GUI_HERDR_LIVE_0`/`GUI_HERDR_LIVE_1`;
those outputs are absent from the typed commands. Ctrl+B then q detaches
twice with actual status0, reconnecting to the same daemon PID10/PPID1 and
preserving previous visible output. The original `session stop minik-live`
exits0; the proof waits for daemon disappearance, closes Terminal/WM and
recovers the exact original27799 free pages and three processes before HALT.
Both CPUs report a65536-byte dispatch-stack budget with25136 bytes remaining.

Evidence is `build/herdr-graphical-color-2-zd9spzge`: `results.json`,
`serial.log`, both original/live/detached PPM/PNG captures and
`pixel-checks.json`. Both live captures have exact native border RGB `1e1e2e`,
tab background `89b4fa` and panel background `181825`, not approximated palette
colors. The final unsupported count is170; mouse, queries and other unsupported
protocols have not been claimed or hidden. The rich host SHA256 is
`34a1ee5ca394b59a591074b6b255238f26d1ad354abc0cb1a0e79936555b6107`.
This verifies the original textual TUI inside a graphical window, **not GPUI**.
