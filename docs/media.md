# Native video backend

Minik's own software player decodes real MPEG-1 video, not MP4/H.264,
WebM, YouTube, Netflix or DRM. Maximum dimensions are 320x240;
width/height must be even for the decoder's 2x2 YUV conversion. Complete
compressed inputs/segments are limited to 1 MiB, and at most 1800 pictures
are accepted. MPEG-1 program streams and elementary streams are supported.
MPEG audio is not presented: `audio_supported()` is false. No audio device,
PCM syscall or physical-speaker proof is implemented.

`apps::media::Player` owns 497 mapped 4-KiB pages, including a fixed decoder
arena and two RGB24 buffers. `frame()` borrows the displayed buffer; decoding
a future frame never changes that buffer before presentation. `tick(now_ms)`
uses the caller's monotonic clock and decodes at most eight frames. Pause,
resume, bounded rewind-and-decode seek, end/error states and actual
decoded/presented/dropped/late-frame counters are exposed. Nominal duration is
computed from validated picture count and constant sequence rate at open;
malformed pictures/decoding errors are still reported, not concealed.
At end, playback position equals duration; seeking exactly to that endpoint
retains the last frame and enters Ended, while beyond-duration seeks fail.
Decoder calls are serialized by an atomic guard; a
concurrent attempt returns `Busy` rather than sharing allocator state.

The native loader reuses Minik HTTP/TLS, permits HTTPS only, and releases its
256-page compressed-input scratch mapping. Local file access must come from
an explicitly trusted UI file-open decision; remote HTML must not construct
`Source::TrustedFile`. Loading is blocking and bounded by the existing HTTP
limits/timeouts. A browser must dispatch it through its network owner, never
from a WM paint/tick callback. No worker or concurrent TLS context is created
by this module. Drop releases player mappings; kernel process exit/kill also
reclaims mappings and the existing exclusive Display lease.

## Desktop resource lifetime

The composed desktop's red close control releases Browser and Video resources,
rather than retaining their large arenas behind an invisible window. Reopening
constructs a fresh instance. Browser requires its owning arena lifetime guard;
dropping only the outer window wrapper is not sufficient. Video's synchronous
player has no decoding worker: its drop closes any audio output before its
decoder mapping is released. Yellow minimize still retains app state.

This distinction lets subsequent Music playback use the existing explicit
2048-page desktop profile without increasing any kernel/global quota or the
64-KiB stack. `tools/finished-apps.py --gallery --indices 2 3 8 2 3 8 2 3 8`
exercises repeated Browser/Video close followed by actual Music playback.
The same runner preserves native framebuffer captures, source-disk checksums,
exact staged-payload identities, its own driver checksum and final resource
recovery. Video must log a successfully loaded native RGB24 frame before its
capture; opening only a loading or error window does not satisfy this gate.
Frozen `--disk` inputs may use V4 or V5. The runner validates the actual format
and checks each expected file's length and SHA-256 from the disk; V5 extent
payloads are hashed incrementally rather than read through V4 offsets.
The reserve remains eight free data nodes with autoboot, or nine without it.
New expanded disks use the existing V5 builder; old V4 disks are not converted
in place.

The standalone optional `mediaprobe /data/clip.mpg [--loop]` uses the existing
native Display/PS2 interface: Space pauses/resumes, R seeks to zero and Escape
closes. `--scale4` adds a centered nearest-neighbor view (up to 4x, bounded
to the display) and a small help/audio-status label, retaining the original
codec pixels and bounded scanline uploads. Default 1x coordinates stay unchanged.
This private opt-in demo requests a 2048-page *process* limit before
allocation; it does not change kernel/global defaults or the 64-KiB stack.
The standalone process footprint must be measured from guest `mem`/process
information; 497 pages is the media mapping, not total app ownership.
The probe prints actual `owned_pages` from the kernel runtime process metric,
including its executable, page tables, stack and touched media pages.

## Adaptive streaming subset

`media::hls` parses HLS master/media playlists and `Adaptive::next_segment`
fetches the selected real playlist/segment through a caller-owned `Transport`.
It decodes each download before accounting it. Actual byte counts and elapsed
download time feed a throughput EWMA; 25% headroom and low-buffer fallback
select the next rendition. Stats include downloaded bytes/time, bandwidth,
switches and buffer-budget overruns. These overruns compare download time with
the caller-supplied playable buffer; they are not hardware/audio underruns.
The network owner supplies real playable buffer time.
Fetching is separate from frame ticks. This is a bounded VOD subset, not a
complete HLS implementation:

* At most four variants, 32 segments and 8 KiB per playlist.
* `EXT-X-INDEPENDENT-SEGMENTS` on the master and VOD/endlist on media playlists.
* Clear 188-byte MPEG-TS with repeated single-packet PAT/PMT (CRC checked),
  one MPEG-1 video PID (`stream_type=0x01`), continuous packet counters and
  independent initial I pictures.
* Renditions have identical segment sequence/count/durations, but may differ
  in resolution. HTTPS or relative references only.
* Encryption, DRM, live/event playlists, byte ranges, discontinuities, fMP4
  and unsupported selected video codecs are rejected. Audio tracks (including
  MP2/AAC) are ignored and explicitly unsupported, never silently claimed as decoded.

`media::native::Hls` is a sequential HTTPS network owner using the shared
`http::stream_get_resolved` helper. Relative paths resolve against the final
redirected manifest URL; HTTPS downgrade remains forbidden. It retains a
260-page scratch mapping and returns independent owned players. The standalone
probe accepts `mediaprobe https://HOST/master.m3u8 --hls` and holds at most two
players. Its private sequential prefetch deliberately blocks between network
operations; measured late frames/buffer-budget overruns expose that limitation. Do not reuse
this proof loop as the integrated WM's network architecture.

## Reproduction and provenance

`python3 tools/media-fixtures.py` generates original FFmpeg test-pattern clips
and independent RGB reference output. Small compressed regression clips and
one independently decoded reference frame are committed under
`apps/media/fixtures`; ordinary library tests need no FFmpeg or generated
build-directory files. Reproduce those assets with
`python3 tools/media-fixtures.py --out apps/media/fixtures --reference-frames 1`.
They are original generated patterns, not the authorized NASA footage.
FFmpeg's TS muxer incorrectly marks
MPEG-1 as stream type 2; the fixture generator corrects PMT type/CRC without
changing any elementary video bytes. `cargo test --offline -p minik-apps --lib`
checks reference decoding, changing frames, pause/seek/end, TS rejection,
strict playlists and real throttled loopback downloads/resolution changes.

Build the optional native binary using the existing offline target flags.
Inside the cached `minik-storage-dev` image, run
`python3 tools/media-native.py --iso /baseline.iso --cpus 2`
(also 4). The script copies a read-only stopped production ISO, provisions
only private disks, captures genuine guest framebuffers, verifies PS2 controls
and exact normal/kill reclamation, and leaves a stopped reusable demo pair.
No host player renders the video.
`python3 tools/media-https.py --iso /baseline.iso --cpus 2` (also 4)
builds an isolated additive-test-CA executable and proves actual guest HTTPS
moving frames, redirected HLS relative paths, downloaded/presented 160x120
versus 320x240 TS renditions selected by real slow/fast fixture throughput,
certificate rejection and exact resource reclamation. Its ISO/disk/CA and
packet capture are private; production trust roots are not replaced.

The vendored decoder is **pl_mpeg**, MIT licensed, upstream
<https://github.com/phoboslab/pl_mpeg>, pinned commit
`c871f2be022ece7ef4f64230b4fb8e1fb9eb6023`. Its upstream SPDX license identifier
and author credit are retained in `apps/media/pl_mpeg.h`; the complete MIT
terms and provenance are provided in `apps/media/NOTICE`. Include that notice
with distributed native executables containing the decoder. The private proof
scripts also stage it alongside their binary. Local modifications check the three allocation sites
used by the elementary-video wrapper, reject oversized/invalid-rate sequences,
and preserve fixed-memory buffers instead of discarding them (necessary for
bounded rewind and correct EOF). Invalid picture/slice/macroblock geometry,
motion interpolation bounds and invalid DCT runs report a decoder error
before affected pixel accesses; the wrapper stops rather than presenting
silently ignored corrupt pictures. Custom allocation is confined to the supplied
fixed arena; no libc allocation, global heap or user MMIO/DMA is exposed.
The build requires a host C compiler/archiver, or the existing native
`x86_64-linux-gnu-gcc/ar`; no Cargo network dependency was added.

An additional ignored host test, `media::tests::authorized_footage`, takes
`MINIK_MEDIA_SCENIC` and `MINIK_MEDIA_SCENIC_REFERENCE` paths and verifies
complete decoding against independently generated FFmpeg RGB output. It was
run on parent-authorized NASA/JSC ISS footage, including the textured
320x180 Earth Views clip, not just the generated regression pattern. The
native proof accepts `--clip`, `--reference`, `--width`, `--height` and
`--scale4` for the same footage. The authorized assets and disposable private
proof images/disks are not committed.

## Native performance measurements

The optional native `Player::begin_profile()` / `profile()` API measures MPEG
decode and YUV-to-RGB work separately from `tick()`'s displayed-frame copies.
Profiling is disabled by default; reading a profile before starting it returns
`ProfileDisabled`. Counters use fenced guest TSC intervals, include preemption,
and are **not physical CPU-cycle or GPU-acceleration measurements**.

`mediaprobe /data/earth.mpg --profile` additionally records RGB row packing,
scanline submission, maximum tick/presentation delays, and exact owned/free
pages before load, while paused, after playback and after closing. Add
`--headless` for real-clock codec-only playback without acquiring Display,
or `--scale4` for the centered CPU presentation. No synthetic playback clock
or host decoder is used. `tools/media-profile.py --iso /baseline.iso
--clip /work/build/media-scenic/earth-views.mpg --fast-clip /fast.mpg
--cpus 4 --evidence /work/build/NEW-PROFILE` stages private footage/binary/notice
and compares codec-only, 1x and 4x paths on the same guest (also run with 2).

For the authorized 200-frame, 25-fps Earth Views clip, a quieter-host 4-CPU
measurement presented every frame codec-only, but only 31 at 4x: decode
approximately 615 ms, RGB conversion 246 ms and frame copies 25 ms total,
versus 7297 ms of display work. Scanline submission accounted for 7072 ms
of that display total, compared with 133 ms of row packing. These are
calibrated guest-TSC elapsed estimates, not a promised playback rate.
The dominant cost is synchronous scaled presentation, not the decoder or
RAM. No speculative catch-up/codec rewrite was made from these results.
Owned pages rose from 251 before loading to 388 paused and 541 after
playback, then returned to 251 on close; whole-process exit restored the
exact 28334-page free baseline. Compare changes under the same host load;
pausing other VMs is not evidence of a code optimization.
