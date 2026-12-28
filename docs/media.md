# Native video backend

Minik's own software player decodes real MPEG-1 video, not MP4/H.264,
WebM, YouTube, Netflix or DRM. Maximum dimensions are 320x240;
width/height must be even for the decoder's 2x2 YUV conversion. Complete
compressed inputs/segments are limited to 1 MiB, and at most 1800 pictures
are accepted. MPEG-1 program streams and elementary streams are supported.
Program streams can additionally contain bounded MPEG-1 Layer-II (MP2)
audio through native AC97 when available. `audio_supported()` means an
output device is actually attached; missing hardware is reported explicitly,
with video-only playback still available. Modern audio codecs and TS/HLS
audio remain unsupported.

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

## Native audio

The optional MP2 decoder uses a separate 82-page process-owned mapping.
Its short-video profile accepts fixed 48-kHz MPEG-1 Layer-II with constant
bitrate/channel mode, no CRC/free bitrate/padding, at most 256 KiB compressed
audio and 1800 MP2 frames. Output is interleaved stereo S16. Frame bounds,
allocation failures and invalid bitrate indices are checked; rewind clears
synthesis history. Decoding is approximate, not bit-exact/high-fidelity:
the original stereo fixture measured relative RMS error 5.71% and correlation
0.99971 against independently decoded FFmpeg PCM.

`Player::enable_audio()`, `audio_present()`, `audio_supported()`,
`audio_error()`, `audio_status()` and `set_volume(0..1000, muted)` expose the
backend. `native::open` attempts attachment; `open_bytes` leaves that choice
to its caller. Play, pause, seek, restart and end control both tracks.
Actual consumed PCM frames drive video timing, not queued samples.
After shorter audio genuinely drains, video continues with monotonic time.
Arbitrary timestamp offsets/discontinuities are not implemented. Queue
filling is bounded/nonblocking; drop stops output before freeing mappings.

Syscalls 267--271 provide OPEN, WRITE, STATUS, CONTROL and CLOSE with a single
administrator/non-jail PID-owned lease. OPEN accepts 48000 Hz, stereo, S16.
WRITE copies 2..2048 interleaved samples (an even count) into kernel-owned
DMA; a full queue returns `WOULD_BLOCK`. STATUS contains six 64-bit fields:
rate, played stereo frames, queued stereo frames, underruns, flags and error.
PAUSED/RUNNING describe requested state; DRAINED reports consumed queued
frames after a requested drain. Actual device failures return errors.
CONTROL operations PLAY=1, PAUSE=2, FLUSH=3, DRAIN=4 and VOLUME=5 accept zero
values except VOLUME: lower 16 bits are 0..1000 and bit 16 is mute.
Volume is quantized AC97 attenuation, not linear software gain; FLUSH resets
the hardware clock.

CONTROL also has additive MASTER_SET=6 and MASTER_GET=7, independent of the
PID-owned stream. Both require administrator/non-jail credentials **and the
current root display lease**. SET accepts the same packed level/mute word as
VOLUME and returns zero; GET requires a zero value and returns that packed
word. Other argument/reserved bits, levels above 1000 and nonzero unused
syscall arguments fail explicitly. GET does not poll, acquire, reset or alter
the stream. Missing/failed hardware returns an error, not a fictional level.

The master starts at 1000/unmuted and survives stream open, flush and close.
The driver combines the two normalized levels using a bounded 32-bit product
divided by 1000, then applies the existing quantized AC97 attenuation. Either
mute flag or a zero effective level mutes the codec. PCM buffers are not
reformatted or software-scaled; legacy stream controls behave identically
with the default master. No syscall number, AudioStatus layout, DMA page,
IRQ route or quota is added. Focus does not invoke master or stream controls.
`audioprobe --master` exercises actual PCM with a separate stream-owning PID,
readback, both mutes, combined levels, reopen, invalid arguments and display
lease revocation. `--denied` checks unprivileged access; `--master-absent`
checks explicit absence while owning the display.

Close, normal/fault/kill exit, UID drop and jail entry retire the lease.
The Intel 8086:2415 ICH driver uses 33 kernel-owned boot DMA pages, bounded
polling, disabled own INTx/engine IRQs and unchanged shared device routes.
Stop/reset timeout is 100 ms; failure quarantines DMA rather than recycling
possibly active pages. No user DMA/MMIO, global quota or stack increase is
introduced.

Generate original test-only stereo/AV fixtures with
`python3 tools/media-fixtures.py --audio --out build/audio-fixtures`.
After building native apps and a private full-root ISO, run
`python3 tools/media-audio.py --iso build/minik-audio.iso --cpus 2
--evidence build/NEW-AUDIO-PROOF` (also 4, using fresh evidence paths).
The proof checks guest MP2/AC97 PCM against independent FFmpeg output,
pause/mute/seek/drain, underrun/recovery, AV controls/shorter audio,
permissions/ownership and normal/fault/kill/UID/jail cleanup, plus explicit
missing-device fallback. Its private QEMU WAV capture checks actual stereo
440/660-Hz channels and silence. This is **not physical UTM/Mac speaker
proof**. NASA Earth Views footage is intentionally silent; test tones are
never represented as its original audio.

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

## Free music player

`apps::music::Player` and the optional `music` executable reuse MP2/AC97,
without acquiring Display or starting another WM. The collection contains
twelve complete CC0-1.0 recordings by pauliuw, Joth, congusbongus and SRG774.
The original Final Bell, Night and Inspiration files are unchanged.
Additional official publications are The Field Of Dreams, Bossa Nova,
Two Left Socks, Funked Up and five music tracks from Dark Sci-Fi Audio Pack.
Original/converted hashes, license and conversion provenance are in
`apps/music/catalog.json` and `apps/music/NOTICE`. Complete recordings are
converted without trimming to stereo MP2 / 48 kHz; eleven use 64 kbps.
Two Left Socks uses 32 kbps to retain its entire 200-second recording within
the unchanged 1 MiB input bound. No MP3/OGG runtime decoder is implied.
The twelve payloads total 7,035,936 bytes; only the selected song is mapped.

The desktop Music Library searches titles, artists and licenses using bounded
48-character ASCII input. Click the search field or press `/`, type, then
Enter to return to playback shortcuts. Up/down choose matching tracks;
Page Up/Down or the page buttons scroll a five-row viewport. Filtering and
paging do not replace the playing decoder. **On device** selects local MP2
recordings. **Sources** browses verified official publication URLs, authors,
licenses and original formats without fetching a URL or changing playback.
These are bundled provenance records, **not a live online catalog**.

Native online streaming is **not implemented**. The official originals are
MP3/OGG, not supported native MP2 streams, and the current MP2 decoder
validates a complete bounded input before opening. Streaming HTTP bytes into
a complete-file buffer would still be full-download playback, not playback
before EOF. The shared Browser network owner also has no stable responsive
Music callback; adding HTTP to WM callbacks would block input/paint. This
unit does not add a competing HTTP/TLS stack, codec, worker, remote account,
hidden proxy, runtime conversion or simulated network state. Offline Library
and playback need no network. Consequently TLS/slow-download/cancellation
streaming claims are not made.

Stage the stripped `music` binary as `/data/music-player`, all songs/catalog
under `/data/music/`, and the decoder/music notices. Run it with an optional
song number (1..12), or `--list` without an audio device. Space toggles playback;
N/P select next/previous, 1/2/3 select directly, R repeats, M mutes,
+/- change volume, A/D seek ten seconds, S stops/rewinds and Q quits.
`--background &` never reads shared terminal input and can be stopped with
PID-specific shell kill. Foreground exit restores the actual prior terminal
mode. Actual PCM drain advances the playlist; the final song stops.
Switching is bounded, not gapless.

The shared Player exposes selection, next/previous, play/pause/stop, position,
duration/state, repeat, seek, volume, PCM status and bounded tick. Stop resets
both position and PCM clock. Its explicit full-song decoder profile permits
1 MiB compressed input and 18000 MP2 frames in 274 mapped pages; the short
video profile remains unchanged. The standalone executable opts into a
1024-page process limit before loading; kernel/global defaults are unchanged.
Missing files, unsupported media and unavailable hardware return explicit
errors, never simulated playback.

Reproduce assets with `python3 tools/music-assets.py`; pinned original and
encoded hashes reject changed downloads or encoder output instead of silently
repinning. FFmpeg is a host encoding/reference tool only.
Run `python3 tools/music-native.py --iso build/minik-audio.iso --cpus 2
--evidence build/NEW-MUSIC-PROOF` (also 4) for native PCM controls,
stop/seek/drain/advance/repeat, background input isolation and cleanup/absence;
The default proof additionally opens and checks real PCM-clock playback and
pause for each added song; `--full-playlist` plays all twelve in real time.
`tools/desktop-music.py` exercises native GUI search, no-results, paging,
source metadata without replacing the PCM owner, added-track playback and
close/reopen/reclamation. `python3 tools/test-music-library.py` verifies all
shipped hashes, fixed-frame durations and per-recording provenance.
The ignored
`full_music_independent_pcm_reference` test uses `MINIK_MUSIC_REFERENCE`
pointing to a matching `.pcm` for each catalog entry. Decoding remains
approximate, not bit-exact/high-fidelity. These guest WAV proofs do not
establish deployment or physical UTM/Mac speaker audibility.

## Video URL and shared native session

Video has an **Open URL** field (`Ctrl-L`, `Meta-L`, or File > Open URL).
Enter submits the URL; Escape cancels editing or an active load. Existing
trusted local-file launch arguments remain separate from URL input. A remote
URL never falls back to opening a local path.

`media::source::MediaSource` classifies bounded HTTPS sources and official
YouTube watch/shorts/embed/live or youtu.be forms with an eleven-character video
ID. Invalid YouTube forms return errors rather than becoming direct media.
Recognizing a YouTube URL is **not playback**: the current session returns
`YouTube todavia no disponible` before starting a network request. It retires
the previous picture/audio, never substitutes a local clip or launches Browser.
No YouTube resolver or access-control workaround is included.

`media::session::Session` is the reusable native owner, not a second HTTP stack.
The existing loader exposes owned `native::Loaded` bytes; `native::open`
retains its legacy MPEG behavior. One task fetches a complete bounded input
using the existing transport and `request::Control` cancellation/deadline.
Only immutable input crosses that task boundary. The GUI constructs and owns
the actual MPEG or optional modern decoder/player; no `Send` implementation or
cross-thread decoder borrowing is added. Replacing/cancelling a load discards
retired results; closing cancels the owned task, whose final reference releases
its input/job mapping and whose detached native task is reaped by the kernel.
Transport ownership, allocation, TLS and timeout failures remain visible.

Direct HTTPS playback requires downloading the **complete** supported file,
at most 1 MiB, before decoding. It is not incremental/live streaming, MSE or a
DASH audio/video merge. MPEG playback preserves pause/restart/seek and genuine
MP2 audio (or an explicit video-only state). The `modern-media` build can route
a complete muxed WebM file through the same session, with the strict profile
below; its restart reloads the source and seek remains unsupported. A modern
Video build is opt-in and does not increase the existing 2048-page desktop
profile or the 64 KiB stack. Combined WM allocation failures are errors, not
permission to raise quotas. Frame/decode costs still apply on the GUI owner;
asynchronous source fetching is not a hard-real-time rendering guarantee.
The retained Video model occupies one separately owned, compile-time-bounded
VM page, released on close through the existing desktop model owner. Its
out-of-line constructor keeps URL/session initialization scratch out of other
application-opening paths. This avoids stacking that scratch beneath Browser
construction on the unchanged 64 KiB desktop stack; no Browser/JS arenas or
limits are reduced.

`tools/video-url-native.py` is an opt-in private-QEMU integration gate. It
requires an explicitly supplied immutable ISO/hash, a stripped
rich WM (`web-fonts,messages-async`, optionally also `modern-media`), the existing
`browser-request` example, original AV fixtures and a fresh evidence directory.
For HTTPS fixtures, build that WM with `MINIK_TLS_TEST_CA` pointing to the
disposable CA generated by `tools/tls.py::certificates`; production roots remain
included. Never promote that test-trust artifact. The gate exercises real PS/2,
decoded scanout samples, PCM/EOF, malformed/oversize/TLS/deadline errors,
cancellation, old-frame retirement, and same-WM close/reopen reclamation. Run
separately with 2 and 4 CPUs; `--no-audio` checks the honest MPEG video-only path.

The optional `--seed/--seed-sha256` inputs use an offline-verified full seed
instead of booting a formatter. `--canonical-binary/--public-url` additionally
exercise the production-trust executable in the same guest, independently of
the additive-CA fixture executable. `--retained-clients` opens actual Apple
and Music in a separate fresh desktop lifecycle and records the real Browser
outcome, Video admission and post-close reclamation. An error/partial Browser
is recorded as such, not relabeled a complete page or simultaneous three-app
playback. Video load errors report the current VM reservation/limit as well as
resident pages; none of these samples is a continuous high-water measurement.

The private WindowV2 integration cut passed six sequential 128 MiB gates:
default, optional modern, and MPEG without an audio device, each on 2/4 CPUs
(104 cases). Both codec paths compared decoded paused RGB samples with actual
scanout; the audio-enabled runs captured nonzero guest AC97 PCM. All six restored
their exact same-WM and process-exit free-page baselines. Sampled WM-owned pages
reached 517 in the default runs and 721 in the modern runs, under the unchanged
2048-page profile and 64 KiB stack; these are sampled observations, not continuous
high-water measurements or a concurrent Browser/Office residency guarantee.
The default 2/4-CPU trace runs presented 36/33 of 50 MPEG frames, dropping 14/17.
Modern reload reached 192000 played PCM frames on each CPU configuration, with
6/0 underruns respectively. This proves native playback, not production
real-time fluency or physical Mac speaker output. Cancellation observations
span 76-123 ms for the literal-IP slow-header fixture; arbitrary DNS/connect
stall responsiveness is not established.

The local evidence manifest is `build/video-url-native-handoff.json`. Its
unchanged kernel5170 ISO plus exact private userspace must not be described as
a complete latest-main ISO. The additive-test-CA WM artifacts are private,
not release binaries: their 1601840/1930000-byte stripped sizes fit the 2 MiB
legacy file cap but exceed the separate 1 MiB signed/store cap. These gates
do not establish YouTube playback; the unavailable/retired-frame checks remain
negative tests.

### Isolated 878 integration qualification

The later integration based on accepted Music revision `878f5c3` uses runtime
`49538f5` and the accepted ABI-239 boot image, not the historical kernel5170 cut
above. Four new 128 MiB gates completed: default and `modern-media`, each with
2 and 4 CPUs, totaling 78 cases. The default 2-CPU gate uses fail-fast controller
`9191bd3`; the other three use source-derived launcher controller `08e7b1c`.
The former checks all five opened-app records immediately against the expected
name; both launcher and Video dock positions derive their indices from native
source. Fresh desktop lifecycles reset the tracked pointer to the actual
1280x800 desktop center.

All four preserve exact same-WM close/reopen, retained-client Video-close and
global exit free-page baselines. Global free pages return to 27395 on 2 CPUs
and 27363 on 4 CPUs. Production-trust executables retain all 113 pinned roots,
without the fixture CA; private fixture executables add only that CA. The modern
production-trust runs decode the pinned public 320x240 WebM, verify paused
decoded RGB points against scanout, and reach EOF with 130048 played PCM frames.
Both public runs report 77 native audio underruns: this is not evidence of
real-time fluency or gap-free sound. Default builds explicitly reject the
modern codec. These four gates do not repeat the older no-audio-device profile.

The retained Browser genuinely receives Apple HTTP 200 with 2506 nodes, but
hits the explicit 30-second text-fallback deadline with zero paints and
unsupported font-face/CSS/JS diagnostics. This is not Apple rendering
equivalence. With Browser and Music retained, both Video profiles honestly
reject admission with quota error -141 at 1699/2048 reserved pages. Closing
Video restores the exact held baseline, and Music still pauses/resumes and
produces nonzero captured PCM. No simultaneous three-app playback is claimed.

The original native stack fault and subsequent wrong-Arcade controller attempt
remain preserved as failed/incomplete evidence, not successful retries.
Actual ELF prologues show a 59328-byte visible Browser-opening chain in all four
binaries; this is static frame analysis, not a measured native stack watermark.
The exact binaries remain built from `49538f5`; later controller/documentation
changes do not rebuild them. The local final record is
`build/video-review/qualification-v2/final-review.json`. Qualification applies
only to this isolated 878 composition, not a combined Widgets/PDF/editor release,
a promoted ROOT binary, a new UTM image or the separate signed/store size cap.

## Opt-in modern backend

The separate opt-in `modern-media` dependency cut adds a bounded complete-file
WebM VP9-profile-0 / stereo Opus backend and private `modernprobe`; see
`apps/media-modern/README.md` for exact profile, ownership API, licenses and
native/reference reproduction. It does not replace this MPEG/HLS path, add
Browser integration, support incremental modern streaming or establish
YouTube playback.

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
