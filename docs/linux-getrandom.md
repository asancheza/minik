# Bounded Linux getrandom subset

The existing explicitly selected Linux x86-64 personality dispatches syscall
318 to the existing native entropy backend. Flags zero and `GRND_NONBLOCK` are
supported; unsupported `GRND_RANDOM` and `GRND_INSECURE` are diagnosed with
`ENOSYS`, and invalid bits/combinations return `EINVAL`. No entropy source,
cryptographic algorithm, fallback, stack size or process quota is changed.

Transfers validate user memory in bounded 256-byte pieces, preserve already
copied prefixes on interruption or later pointer failure, and yield between
pieces. Blocking source unavailability waits cooperatively; nonblocking source
unavailability returns `EAGAIN` without copying provider scratch. Cancellation
uses the current native pending-exit/signal state, not Linux signal handlers or
masks. A later Linux signal implementation must update that interruption hook.

`python3 tools/test-linux-random.py` checks the production syscall's transfer,
flag, pointer, partial-progress and cancellation paths using a deterministic
provider stand-in. It does not assess the entropy source or cryptographic quality.

The pinned owned `tools/linux-signal-probe.c` fixture includes an independent
`entropy-minik` mode selected before signal-handler setup. Build it statically
for x86-64 with the existing GNU/musl toolchain; GNU additionally uses
`-Wl,-T,tools/linux-signal-probe.ld`. In an isolated guest stage that binary and
run `linux-run /data/signal-musl entropy-minik`: require the
`linux entropy: counts/canaries/getentropy/flags/pointers OK` marker, actual
status 37 and full process-frame reclamation. This is a required native gate,
not a recorded result. The fixture's other signal modes are **not** supported
or qualified by this syscall port. No libc, Linux signal subsystem, private
profile, Darwin runtime or proprietary client is imported by this change.
