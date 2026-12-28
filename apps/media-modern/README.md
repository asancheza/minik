# Opt-in modern media dependency cut

This is a software WebM / VP9 / Opus backend, not a YouTube player. Build only
with the `modern-media` feature; default applications, legacy MPEG/MP2, Browser,
WM, HTTP/TLS, kernel, audio ABI and quotas are unchanged.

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

The demuxer still parses all media elements; the small outer-extent check only
prevents a truncated complete-file input from being mistaken for natural EOF.
Dimensions and allocations remain bounded even if bitstream metadata disagrees.

`Decoder::open_bytes` owns its input, C state and a bounded allocator arena.
`next_event` returns a video timestamp, an audio timestamp/sample count, or EOF;
`frame()`/`pcm()` borrow until the next mutable decoder call. C calls use the
existing font arena's checked split/coalesce pattern and a process-local
serialization guard. Compiler-internal setjmp/longjmp stays entirely inside C;
no libc jump-buffer ABI or Rust unwinding is involved. No decoder or frame can
be transferred concurrently through the safe API.

`native::Player` owns that Decoder, four bounded RGB slots and the existing
PID-owned AC97 Output. It provides `open_bytes`/`from_decoder`, `enable_audio`,
`play(now)`, `pause(now)`, bounded `tick(now)`, `frame`, `status`, `state`,
`position_ms`, `info` and `cancel`. PCM hardware progress drives video timing;
a video-only tail after exhausted audio uses monotonic elapsed time without
moving the timeline backward if audio resumes. A short audio track currently
records an actual device underrun before demux EOF; this counter is not hidden.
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

The fixed ring retains the displayed frame plus at most three future frames,
allowing PCM lookahead of up to 200 ms without retaining an unbounded paint
queue. Decoder errors invalidate its last borrowed event and require a new
Decoder; retrying the failed C state is not permitted.

## Reproduce the private proof

Generate original patterns/tones and independent FFmpeg native VP9/Opus decoder
references, not an online or copyrighted clip:

```
python3 tools/modern-fixtures.py --out build/modern-fixture
MINIK_MODERN_FIXTURE=$PWD/build/modern-fixture \
  cargo test --offline --locked -p minik-apps --lib --features modern-media \
  media_modern:: -- --include-ignored --nocapture
```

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
