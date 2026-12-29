# Voice Memos

Voice Memos is an embedded native MinikWM client, opened from Applications.
Its original dark two-pane UI uses the existing licensed Inter atlas and WM
decorations, not Apple assets or an additional window frame. Search matches
titles only. No transcription, speech service, effects, or advanced editing
is implied.

Record (or `R`) explicitly opens the real microphone using the shared
[`minik_user::audio::Capture`](audio-capture.md) API. Merely opening the app,
searching, selecting, painting, or replaying never opens an input device.
`Space` pauses/resumes capture, `S` stops and saves, and Cancel confirms
discard. Pausing releases the token-owned capture session; resuming opens a
new one and can report BUSY if another client acquired it. No pause gaps,
missing samples, fixtures, or silence are synthesized. A packet loss,
overrun, read failure, or three seconds without input stops capture and
leaves the partial draft available for Save or confirmed discard.

Saved notes support selection, Play/Pause (`Space`), rename (`N` or F2), title
search (`/`), permanent deletion with confirmation (`Delete`), and list
pagination (`PgUp`/`PgDn`, Prev/Next). Native WM close or desktop quit releases
audio immediately and requires a decision for an unsaved draft. Dismissing
that dialog keeps it paused so it can still be saved. Minimize is not close:
an explicitly started recording continues and retains its visible MIC ON
state when restored.

## Files and bounds

Recordings are canonical RIFF/WAVE PCM16, 48,000 Hz, two channels, in
`/data/voice-memos/TITLE.wav`. A writable **MinikFS v4/v5** volume is required:
the older v3 lacks safe rename/delete/resize. A non-mutating NOREPLACE check
rejects unsupported storage before microphone acquisition.
Titles are 1-40 printable ASCII bytes, trimmed,
without path separators or colons. New directories use mode 0700 and new
recordings 0600. The bounded catalog holds 64 notes and enumerates at most
1024 directory entries; it reports invalid WAVs, leftover pending files,
or a full catalog rather than silently accepting them. External formats
or WAV layouts are not imported.

PCM is streamed through one 4096-byte buffer, not mapped in full. Capture uses
the owner's shared AC97 input implementation and opaque session token; the
app never accesses device registers, DMA, a host microphone API, or another
client's input handle. Playback uses a separately acquired existing native
`audio::Output`; BUSY does not close an output owned by Music or Video,
including clients sharing MinikWM's PID.

The duration limit is the actual `file_limit` minus the 44-byte WAV header,
divided by four bytes per stereo frame, also bounded by RIFF's 32-bit size.
At load and before recording, capacity is queried on an exclusively created
mode-0600 regular `.pending` probe, never the library directory. The descriptor
is closed and cleanup attempted even if the query fails. At most eight names
are tried; existing files are never replaced. Probe creation, capacity or
cleanup errors are reported and prevent microphone acquisition.
There is no arbitrary application duration cap or process quota increase.
The supported v4 2 MiB limit gives 524277 frames, about **10.9 seconds per
note**. A filesystem with a larger reported file limit permits proportionally
longer notes. The UI displays this limit and the exact captured-sample clock,
input peak level, mic state, and uncompressed format. Reaching the limit
releases the mic and automatically finalizes/saves, or explicitly reports
the save error and retains the draft. Earlier disk-full or I/O errors are
likewise reported. This implementation deliberately preserves the input's
original PCM rate/channels rather than silently reducing recording quality.

Drafts use exclusively created `.pending` files. Saving truncates incomplete
frames after a short write, rewrites the actual WAV length, flushes, and
renames without replacing an existing note, then flushes again. Errors before
rename retain the draft for retry. A failure after a committed rename/delete
reports unconfirmed durability without repeating the committed operation.
An interrupted process may leave a pending file; the app reports these but
does not pretend they are finalized recordings or automatically capture to
recover them. Rename is a filesystem rename, not an audio re-encode.

Waveform peaks come exclusively from captured PCM or from an incremental
read of the selected saved WAV. A bounded 160-bin peak pyramid preserves
actual peaks as recordings grow. The waveform does not imply a transcript
or use decorative synthetic samples in production.

## Verification and outstanding Native gates

Focused HOST checks:

```sh
cargo test -p minik-apps --lib voice_memos --offline -j 2
cargo test -p minik-apps --lib wm --offline -j 2
cargo run -p minik-apps --example voice_memos_view --offline -j 2 -- /tmp/voice-memos-host.ppm empty
```

The render example supports `empty`, `recording`, `saved`, and `rename`.
It executes the production client painter/font and is visibly labeled HOST.
Its optional PCM fixtures and the test-only filesystem/device adapter are
never compiled into the native application. The adapter tests execute the
actual native client lifecycle, including same-PID BUSY, pause/reopen,
short writes, flush failures before/after commit, exact WAV samples,
capacity auto-save, reopen, playback/drain, rename, delete, no-data timeout,
loss reporting, and descriptor/audio cleanup. They are **not proof of
physical microphone capture or guest filesystem crash consistency**.

The full real Rust user/GUI/Mail/apps/WM graph has additionally been checked
with `rustc --target x86_64-unknown-none --emit=metadata`, including the
shared Capture API with corrected syscall numbers 309/310/311. This checks
types, borrowing, and native dispatch, not C linkage or execution.
Normal `cargo check --target x86_64-unknown-none` remains blocked on this
host by the absent `/opt/mbedtls` build prerequisites; no fake make, TLS
implementation, or trust store is substituted.

A full native link/build in the authorized toolchain and a subsequently
coordinated guest test remain required: real ADC signal, playback through
AC97, actual disk persistence/reboot, pause/resume/BUSY between apps, full
filesystem, closing/error cleanup, and WM input/painting. No VM, Docker,
ISO/release build, frozen bundle, or host-microphone capture was used for
this implementation. These changes do not qualify or modify the frozen
`fuente1b12864` release or its gallery.
