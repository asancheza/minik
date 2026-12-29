# Native PCM capture contract

`minik_user::audio::Capture::open(source)` explicitly starts a capture lease.
Sources are `CAPTURE_INTERNAL`, `CAPTURE_MICROPHONE`, and `CAPTURE_BOTH`.
`Capture::read(&mut AudioPacket)` is nonblocking; `frames == 0` means no data,
not silence. `Capture::close(self)` reports cleanup errors; Drop is a final
cleanup backstop that logs errors. Pause consumers by draining and closing the
lease; reopen to resume. Reopen can fail with BUSY if another consumer acquired
capture while paused.

The kernel requires admin plus the current display lease. It permits one capture
session, even when several desktop clients share a PID. Each open returns a
non-recycled session token. Reads/closes require both PID and token; stale handles
cannot retire a later recording. Process retirement, privilege retirement and
display release retire capture. Capture does not acquire or close PCM playback.

Packets contain `source`, `timestamp_ms` (the system monotonic clock), `frames`
(at most 1024 stereo frames), `samples: [i16; 2048]` (48 kHz stereo S16),
`dropped_frames` (cumulative bounded software-ring losses), and `overruns`
(cumulative ADC ring stalls; missing duration is not invented).
Both mode returns **separate source-tagged packets**, not a software mix.
Unused sample-array elements are not part of a packet.

Internal capture copies only the prefix confirmed consumed by AC97 CIV/PICB or
descriptor completion, never merely submitted buffers. Samples are from the
PCM bus **before codec master/stream analog attenuation or mute**. This is not a
measurement of the speakers. Paused playback supplies no invented samples.

Microphone capture uses the ICH AC97 PCM-in engine, MIC record selector on both
ADC channels, unity record gain, 48 kHz stereo. It does not enable microphone
monitoring, boost, a host microphone, host permissions or VM configuration.
It preserves/restores record selection, gain and ADC power state. Native
availability still depends on the codec, emulated device, input backend and
explicit user/VM permission; zeros from a real ADC may legitimately mean silence
or an unconnected input, and are not proof that a physical microphone is routed.
No USB, webcam, line-in selection or other codec driver is provided.

The input engine reserves 33 DMA pages only during recording; playback retains
its existing 33 pages. A 16-packet kernel capture ring is bounded to about 65 KiB
plus metadata. The ADC's 32 descriptors stop at LVI rather than overwriting
unread data; a stall increments `overruns`, restarts with a new monotonic epoch
and leaves a real timestamp gap. Software-ring overflow drops new packets,
never blocks or steals playback. Stop waits for HALTED before wiping/freeing
input DMA. A non-halting engine's pages are quarantined, an error is returned,
and recording must not be reported as successfully stopped.

## HOST checks, not Native qualification

```sh
mkdir -p target/recorder-host
rustc --edition=2021 --crate-name minik_abi --crate-type rlib abi/src/lib.rs \
  -o target/recorder-host/libminik_abi.rlib
rustc --edition=2021 --test tools/audio-capture-host.rs \
  --extern minik_abi=target/recorder-host/libminik_abi.rlib \
  -o target/recorder-host/audio-tests
target/recorder-host/audio-tests
cargo test --offline -p minik-abi --lib
```

The test executes the real playback and input driver against an explicit HOST
register/DMA model: submitted-vs-consumed PCM, partial completion, no duplicate
samples, untouched playback ownership, ADC DMA bytes, same-PID BUSY/stale handles,
allocation rollback, ring losses, retirement reclaim and non-halting quarantine.
It does **not** prove actual AC97 timing, live recording, input routing or a native
microphone. Those require a separately authorized native gate; no recording is
automatically started by these checks.
