# Opt-in modern media dependency cut

This is a software WebM / VP9 / Opus backend, not a YouTube player. Build only
with the `modern-media` feature; default codec support, legacy MPEG/MP2,
Browser, HTTP/TLS, kernel, audio ABI and quotas are unchanged.

The chosen single route uses Mozilla nestegg (ISC), libvpx 1.17.0 (BSD with its
PATENTS grant) and Opus 1.6.1 (BSD and its documented patent grants). It avoids
introducing a separate MP4/H.264/AAC dependency chain. No modern codec is
implemented from scratch. Complete licenses and upstream source identities are
retained in `vendor` and `vendor-manifest.json`. No codec encoder, network
transport, thread library, DNN, assembly or runtime CPU dispatch is compiled.

## Exact initial profile

* Complete, finite-sized WebM Segment, at most 1 MiB / 60 seconds / 1800 video
  frames. The EBML header must be followed directly by its Segment.
* Exactly two tracks: VP9 profile 0, even dimensions at most 320x240,
  8-bit I420 limited-range, unknown/BT.601/SMPTE.170 colour matrix; and stereo
  Opus at 48 kHz, mapping family 0, zero gain, at most 20 ms per packet,
  pre-skip at most 80 ms, no lacing or discontinuous audio timestamps.
* Standard Opus pre-skip, codec delay and final discard padding are honored.
  BT.601 integer conversion produces borrowed RGB24 frames.
* Encryption, DRM, alpha/stereo/projection/cropping, HDR/high-bit-depth,
  alternate colour matrices, more tracks, live/unknown-sized Segments and
  unsupported codecs/packet profiles return errors. No bypass or conversion.

The demuxer still parses all media elements. A bounded extent walk additionally
checks Segment/Cluster/BlockGroup boundaries and counts media blocks, including
finite-Segment files with unknown-sized Clusters. Incomplete nested elements or
a mismatch between that count and demuxed packets are errors, not natural EOF.
Dimensions and allocations remain bounded even if bitstream metadata disagrees.

`Decoder::open_bytes` owns its input, C state and a bounded allocator arena.
Before initializing codecs, a demux-only preflight counts the exact audio
packets over those same immutable bytes; it does not decode, duplicate the
input, or retain packets or a growing index. The temporary demux context and
packet are freed before reopening the main demuxer. `Info` exposes total and
consumed audio packet counts, including packets producing no PCM after pre-skip
or discard padding. This adds bounded synchronous startup work; the host-only
startup test reports its monotonic duration separately from complete opening
time. Native startup latency remains unmeasured for this follow-up.
`next_event` returns a video timestamp, an audio timestamp/sample count, or EOF;
`frame()`/`pcm()` borrow until the next mutable decoder call. C calls use the
existing font arena's checked split/coalesce pattern and a process-local
serialization guard. Compiler-internal setjmp/longjmp stays entirely inside C;
no libc jump-buffer ABI or Rust unwinding is involved. No decoder or frame can
be transferred concurrently through the safe API.

`native::Player` owns that Decoder, four bounded RGB slots and the existing
PID-owned AC97 Output. It provides `open_bytes`/`from_decoder`, `enable_audio`,
`play(now)`, `pause(now)`, bounded `tick(now)`, `frame`, `status`, `state`,
`position_ms`, `info`, `selection_stats` and `cancel`. PCM hardware progress
drives video timing. DRAIN is requested only after consuming the exact last
audio packet and writing all its pending PCM. Only a drained output after that
point permits a video-only tail to advance using monotonic elapsed time.
An empty queue before audio-track EOS is starvation, not permission to advance
future video. Pause/resume also freezes/resumes a legitimate video-only tail.
The playback profile additionally requires mux interleaving compatible with the
fixed video window: if pending video fills that window, fresh PCM status is
empty, and its oldest queued frame remains future after refreshing PCM time and
retiring due frames, audio must already have reached effective EOS. Otherwise
Player returns `UnsupportedInterleave` with a visible explanation and releases
the output, rather than hanging or reporting EOF. Decoder acceptance alone does
not imply playback support for arbitrary valid WebM mux ordering. Effective EOS
is checked from exact packet consumption and pending PCM before requesting
DRAIN; a not-yet-issued DRAIN is not itself evidence of missing audio.
This is an explicit playback-profile restriction, not independent-track demux,
new preflight validation or general support for non-interleaved files.
The existing audio underrun counter remains untouched: it counts latched,
software-observed queue-exhaustion episodes, not independently measured
physical DMA halt edges or audible clicks.
Each tick
processes at most 16 demux/decode events with nonblocking PCM writes. A callback
can still take tens of milliseconds: this is bounded work, not a hard real-time
guarantee. The standalone row-span display probe can take over 100 ms to paint
on a busy emulated host. The proof records actual decode/paint maxima and
underruns rather than guaranteeing a zero-underrun result under host contention.
Decode/control errors retire the output lease. Cancel invalidates
frames and drops the decoder/output; Drop also releases the RGB mapping.
EOF/restart and seek require a fresh Player in this cut. There is no new Browser
adapter or modern `canPlayType` advertisement.

The fixed ring retains the displayed frame plus at most three queued frames.
Before refill and again before returning from a tick, it retires at most those
three already-retained, already-due frames, keeping the newest due one. It
never crosses a future frame or drops PCM. The existing 16-event budget and
200 ms stop-before-next-event PCM threshold are unchanged (an individual audio
packet can overshoot that threshold). `selected` counts snapshots chosen by
the player, not observed physical paints/presents; `dropped` counts due frames
coalesced without selection. Together they account for decoded frames at EOF.
WM timing summaries are emitted once at EOF and explicitly labeled cumulative
WM counters at that tick boundary, not per-file or complete final-paint timings.
Decoder errors invalidate its last borrowed event and require a new
Decoder; retrying the failed C state is not permitted.

## Reproduce the private proof

Generate original patterns/tones and independent FFmpeg native VP9/Opus decoder
references, not an online or copyrighted clip:

```
python3 tools/modern-fixtures.py --out build/modern-fixture
MINIK_MODERN_FIXTURE=$PWD/build/modern-fixture \
MINIK_MODERN_PUBLIC_FIXTURE=/path/to/retained/bear-vp9-opus.webm \
MINIK_MUX_REPRO_OUT=$PWD/build/modern-host-evidence \
  cargo test --offline --locked -p minik-apps --lib --features modern-media \
  media_modern:: -- --include-ignored --nocapture
```

The public test input is the unchanged Chromium Bear VP9/Opus fixture with
SHA256 `c7fd18fbb644ca6f49c56cf386e679c0290e79cd50234ddfed9945f71bf07deb`;
it is a private interoperability input, not an OS-distributed asset.
Host tests run the production Player/C decoder with only the hardware Output
and clock boundary simulated. They check exact PCM order under partial writes,
pre-EOS starvation (including a pending last write), early audio/video ends,
pause/resume during audio and video-only tail, zero-PCM pre-skip/final packets,
ring wrap/full/catch-up without future selection, malformed nested extents,
cancel/error cleanup, and unchanged independent RGB/PCM references. Test-only
packet/metadata surgery applies solely to the project's original CC0 fixture.
It is not a playback conversion path.
Regression cases also require typed, visible rejection of video before initial
audio and of a final zero-PCM Opus packet blocked behind future video; a
hardware-boundary hook exercises PCM draining during actual decode calls and
effective EOS reached before issuing DRAIN. These are host-only checks, not
native presentation, underrun or latency qualifications.

The catch-up/EOS follow-up has host evidence only; earlier native results do
not qualify this changed source, prove lower underruns, or establish fluency.
The following native reproduction instructions require a separately authorized
private run; no new native run is part of this offline follow-up.

In the existing `minik-storage-dev` image, mount this checkout as `/work` and
the existing Cargo registry read-only at `/usr/local/cargo/registry`. Use
`--pull=never --network none`, `CARGO_BUILD_JOBS=2`, the normal native linker
flags and:

```
MINIK_MODERN_STACK_PROFILE=1 cargo build --offline --locked --release \
  --target x86_64-unknown-none -p minik-apps --features modern-media \
  --bin modernprobe
python3 tools/modern-native.py --iso /baseline.iso --cpus 2 \
  --evidence /work/build/NEW-MODERN-PROOF
```

Repeat with 4 CPUs and a fresh evidence path. The probe opts into the existing
2048-page process profile before runtime buffers, retaining the 64 KiB stack.
The 512-page default cannot reserve this backend's bounded input/arena/frame
regions; that allocation fails explicitly and is also checked for reclamation.
The harness uses only a new private filesystem, actual display/PS2, AC97 WAV
hardware capture, complete guest PCM plus selected RGB frames compared to
FFmpeg, EOF/pause/cancel/kill/reopen, malformed/truncated/unsupported data and
genuine no-device errors. Additional original fixtures exercise Opus SILK mode
and a two-second video tail, including pause/resume after the audio ends.
It checks exact free-page reclamation after every
run. Instrumentation reports observed C call-chain stack consumption, not a
bound on every possible input or the whole Rust+C stack.

The initial generated 160x90 / 15 fps / 4 s clip has 60 video frames and
192000 stereo PCM frames. Larger supported dimensions are not a fluency claim.
There is no physical Mac/UTM speaker claim.

`python3 tools/modern-vendor.py` verifies all vendored identities; optionally
pass `--archives DIR` containing `libvpx.tar.gz`, `opus.tar.gz` and
`nestegg.tar.gz` to compare every non-generated source byte with its pinned
official archive. Generic libvpx headers were generated by configure with VP9
decode only, `--target=generic-gnu --size-limit=320x240`, no threads/high-bit-depth/
runtime-dispatch/examples/tools/docs/tests/WebM-IO/libyuv. Generated
`CONFIG_OS_SUPPORT=0` disables upstream diagnostic POSIX timers; Minik's
monotonic and actual audio clocks drive playback. Opus configuration enables
fixed-point/VAR_ARRAYS/hardening and disables float API, assembly, RTCD,
intrinsics, neural extensions and custom modes. `sources.txt` lists only
decoder-linked translation units. Freestanding wrappers namespace allocation
and the selected libraries' small sort/error/NaN helpers; no general libc
replacement is exported.

## Not streaming or YouTube

`open_bytes` requires a complete bounded muxed file. There is no incremental
feed, append, network worker, separate DASH audio/video merge, MSE, iframe,
postMessage, YouTube URL extraction, account, proxy, signature/challenge logic
or DRM implementation. A Browser/network owner must authorize any future
source and separately supply a legitimate playable resource. A generic
codec/container proof does not establish YouTube playback.
