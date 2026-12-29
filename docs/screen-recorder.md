# Screen Recorder (Silent video Native proof; audio gates remain)

Open **Screen Recorder** in MinikWM's brand menu, or **Meta+F4**. Opening the panel
does not start capture. Meta+F4 requires no Ctrl, Alt or Shift; F4 without Meta
and Meta+Space retain application search. Choose **Internal PCM**, **Microphone**,
**Both (2 tracks)** or **Silent video**, then explicitly press **Start**. The panel
remains visible while recording, including in fullscreen/workspace changes. Start is opt-in;
there is no autostart, hidden recorder, camera, streaming, OBS scenes or host
screen/audio access.

Controls: **Pause / Resume**, **Stop / Save**, **Cancel**, **Close**. Pause releases
audio and stops image sampling. Resume obtains a new audio session (BUSY is an
explicit error) and removes the paused interval from both video/audio timelines.
Stop syncs/closes the file and releases the current image/audio resources;
Cancel empties the recording through its owned descriptor and retains an empty
directory entry. It never unlinks a pathname that another client could have
replaced or renamed. Close stops
and saves before hiding the panel. WM exit also releases capture before GPU
teardown/file finalization. A failed hardware halt displays **CAPTURE STOP
UNCONFIRMED**, retains a red error indicator and cannot be hidden/restarted:
DMA is quarantined until reboot, never unsafely freed or labelled Saved.
An ADC open/resume timeout is also conservatively treated as an unconfirmed
device state, rather than assuming failed startup means capture is inactive.

Each recording uses an exclusive, mode-0600 path
`/data/recording-<monotonic-ms>-<nonce>.mkv`; existing files are never overwritten.
The panel shows the actual path, elapsed active time, committed bytes, missed
video sampling intervals, lost PCM frames, ADC stalls and errors.

## What is actually recorded

In CPU mode, the desktop's real final composited scanline pixels are sampled
**only after successful span submission**, including actual clients, overlays
and cursor.
With independent GPU layers, a separate software composition of the actual
final scene supplies the Recorder; individual layer uploads are not treated
as final framebuffer pixels. A frame is eligible to write only after successful
presentation. This is not a re-rendered mock, host screenshot or direct device
mapping, but neither is it GPU scanout readback or independent proof of GPU
presentation. Start/resume force a full repaint before recording the first image.
Only one current **160x100 top-down BGR24** sample image (48,000 bytes, 12 mapped
pages) is retained, updated by actual damage; no video history is held in RAM.
The whole desktop is nearest-neighbor downsampled to that fixed resolution.

The scheduling interval is 500 ms, **not a verified 2 FPS performance claim**.
Images are timestamped when sampled for storage; missed intervals increment the
visible counter, rather than inventing frames or a constant frame rate. A static
desktop can legitimately produce identical images at different sample times.
Compositor repaint and synchronous disk I/O may stall capture and the desktop.
No native throughput, responsiveness, duration or AV-sync accuracy is claimed.

Audio uses the real [AC97 capture contract](audio-capture.md). Internal packets
contain only DMA-consumed output PCM, before codec gain/mute, not submitted-only
buffers or a measurement of speaker sound. Microphone packets contain actual
PCM-in DMA samples; this code does not configure a host/VM microphone or grant
permission. Hardware/backing/input routing must exist and be explicitly allowed.
Both mode records **two separately labelled audio tracks**, not a synthetic
mix; most players select one audio track at a time. Silent video opens no audio
lease and does not create a synthetic silent track.

Video and audio share the kernel monotonic millisecond clock; the ADC and playback
driver anchor PCM sample positions to it using their 48 kHz sample clock.
Millisecond quantization, codec start latency and hardware-clock drift remain
native validation concerns. Pre-start/pre-resume PCM prefixes are excluded.
Software-ring losses and finite ADC DMA-ring stalls remain timestamp gaps;
there is no silent audio padding, resampling, cloned-frame interpolation or
false fluency. Loss counters accumulate across pause/resume.

## Container, storage and compatibility

The streaming Matroska file contains uncompressed `V_MS/VFW/FOURCC` BGR24
BITMAPINFOHEADER video and optional `A_PCM/INT/LIT` 48 kHz stereo S16LE tracks.
Each block has an absolute millisecond cluster timestamp. The unknown-length
Segment is valid streaming Matroska: Stop needs no large in-memory index/header
rewrite. There are no Cues, duration metadata, compression, MP4 or native Minik
MKV playback claims. Standard ffmpeg/ffprobe interoperability is HOST-verified;
current Minik Video's MPEG support does not thereby acquire an MKV decoder.

Writes stream in chunks of at most 4096 bytes, respecting the existing file
capacity and descriptor APIs. Before opening capture the recorder probes
truncate/sync on its own newly created empty file and verifies that the complete
header and at least one video block fit. **MinikFS v4/v5 are required**:
v3 has a 2 MiB capacity but lacks the required safe truncate/finalization
primitives, and is rejected before recording. MinikFS v4 retains its
**2 MiB per-file limit**; v1/v2/RAMFS are too small for this raw video format.
MinikFS v5 is bounded by the
existing block capacity and currently available disk space. No filesystem,
process quota, global quota or disk image is expanded.

A video image costs 48,000 bytes plus framing; each active audio source costs
192,000 PCM bytes/second plus framing. These are byte-layout costs, **not a
promised recording duration**. File/block exhaustion is explicit and stops
capture. Partial failed block writes attempt truncation to the previous complete
block; failure of truncation is separately reported. A failed start may retain
a small empty/header-only file at its displayed path. Completed prefixes are
retained for inspection, not called a complete successful recording.

## Native Silent video qualification (2026-12-29)

Source `7fe7da12c918a5d9541a1cf3d465fd6f46fda3e9` passed an explicitly
started/stopped Silent video run in a private 2-CPU/128 MiB QEMU guest using the
same ISO/WM as the five-layer GPU proof described in [MinikWM](minikwm.md).
Actual source selection, Recording and Saved indicators were observed through
private X11. After guest shutdown, HOST ffprobe/ffmpeg consumed the new MKV:
two video frames at 6273/7679ms, zero audio tracks, with a decoded frame matching
the composed Settings title, Recorder overlay and surrounding wallpaper.
Free pages returned to the original baseline and the guest halted normally.
The recording SHA256 is
`97605b3851c3d3013b87f7bfa8bb0a4a7c69f84a209e531572aef5d5b974f340`.

The renderer was software llvmpipe (`accelerated=no`), not physical-host GPU
acceleration or UTM. This proves that bounded Silent video path, not a new FPS,
AV-sync, physical microphone, audio-track or overall responsiveness guarantee.

## Checks and remaining gates

Run on HOST, without recording anything or creating a VM:

```sh
python3 tools/test-recorder-host.py
python3 tools/check-recorder-native.py
cargo test --offline -p minik-apps --lib recorder
cargo test --offline -p minik-apps --lib wm_menu_tests
cargo test --offline -p minik-abi --lib
```

The HOST suite executes the actual driver/controller/writer with explicitly
substituted register, DMA, filesystem and syscall boundaries. It checks opt-in,
consumed-vs-queued PCM, real-model DMA bytes, separate source tags, session/BUSY
ownership, partial progress, overrun/drop reporting, allocation failure,
retirement, pause/resume, cancel/close/exit reclaim, short writes, capacity,
rollback failures and unconfirmed stop. Test pixels/PCM are fixtures only.
`ffprobe` verifies tracks and variable packet times; `ffmpeg` decodes exact
orientation/colors and each PCM track byte-for-byte, preserving timestamp gaps.

The Rust-only metadata checker type-checks the real `x86_64-unknown-none`
ABI/user/gui/mail/apps/WM without C linking. It is not a binary, boot, ISO or
native recording qualification. Full Cargo Native checking currently needs
the repository's external `/opt/mbedtls`/certificate and cross-C toolchain;
the macOS host lacks those prerequisites.

The focused Silent video proof above does not complete the other Native gates.
Under separate environment approval, explicitly enable only permitted input
and qualify real playback/microphone tracks, timestamps, losses, responsiveness
and filesystem capacity limits; exercise pause/resume, close, privilege
retirement and missing devices in CPU/GPU modes. A new source or environment
still requires the real kernel/user/WM build and its own qualification.
The private proof did not change a live UTM bundle, companion, release artifact
or immutable `fuente1b12864` binary.
