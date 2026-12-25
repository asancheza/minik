# Eager x87 and SSE2 task contexts

Every logical CPU requires CPUID x87, FXSR, SSE and SSE2; a missing capability
panics explicitly before user dispatch. CR0 clears EM/TS and enables MP/NE.
CR4 enables OSFXSR/OSXMMEXCPT and clears OSXSAVE, FSGSBASE, PKE and CET so
user execution cannot introduce corresponding unsaved task state.
EFER.FFXSR is cleared so AMD fast-FXSAVE cannot omit XMM state in ring 0.
Hardware CPUID capability bits are not hidden: AVX capability may be reported,
but OSXSAVE is not enabled and AVX execution is unsupported. No XSAVE, AVX,
AVX-512, AMX, lazy-FPU ownership, TLS or new syscall/CPU_INFO layout is added.

Each task owns a 16-byte-aligned 512-byte FXSAVE64 image. Fresh process and
thread slots, including reused slots, start with zero x87/XMM data, empty x87
tags/status/pointers, control word 0x037f and MXCSR 0x1f80. Threads do not inherit
the creator's floating-point environment. The image preserves the x87 control,
status, tag, opcode, 64-bit instruction/data pointers, all eight 80-bit values,
MXCSR and all sixteen 128-bit XMM registers. MMX aliases the saved x87 values.
The kernel/compiler no-SIMD flags, ABI records, embedded manifest, frame quotas,
task/process limits, all stack sizes and guest RAM remain unchanged.

## Entry, ownership and return

Only ring-3 full trap dispatch calls `smp::trap_stack`. Its first operation is
FXSAVE64 to the calling CPU's private entry image, before gate contention and
before parking. All code up to that instruction, and all kernel Rust/C and
assembly thereafter, remains general-register-only. Once the gate is acquired,
`handle_trap` validates the original exclusive task lease before copying that
image to the task. Revoked leases discard both frame and floating-point image;
they never write a newly reused task slot. Pending syscall jobs retain the task
image while other tasks run, including during pipe reads and sleeping.

The selected task's image is copied to separate CPU-private return storage and
FXRSTOR64 executes in `leave_kernel`, under the gate, after dispatch Rust has
unwound and before unlocking/iret. No task reference or image address survives
unlock. IF remains clear; a pending rendezvous must interrupt/park that selected
context before reclamation. Kernel-mode timer/IPI notifications bypass capture
and return restoration, so they cannot overwrite an outer ring-3 snapshot.
The separate NMI IST path only acknowledges permanent stop and never uses FP,
copies task state, or returns: stop/ack can interrupt capture or restoration
without exposing/reusing that CPU's state.

When combining with the independent device-IRQ milestone, vectors 48-63 must
branch **before** `trap_stack` to the no-SIMD top half and directly to
`restore_frame`, bypassing both capture and `leave_kernel`. A fast IRQ return
must never restore the last normal-dispatch return image. Actual NIC/disk IRQ
preservation requires validation on that integrated revision, not this branch's
polled-device baseline.

## Focused validation

Inside the existing ARM-native `minik-storage-dev` image (`--pull=never`,
`bash -c`, `CARGO_BUILD_JOBS=2`, offline Rust 1.85.1):

```sh
make image
python3 tools/fpu.py --cpus 1 2 4
make check-fpu
python3 tools/smp.py --cpus 1 2 4
python3 tools/runtime.py --cpus 1 2 4
```

`probe fpu` checks clean task initialization, distinct full x87/XMM images and
control words across oversubscribed syscall-free loops, CPU_CURRENT/yield,
sleep and delayed blocking pipe reads. It checks real x87/SSE2 f64 results,
concurrent processes, whole-process fault/cancellation, repeated fresh-slot
reuse, observed hardware CPU masks/task migration, real timer progress and exact
free-frame recovery. Existing SMP/thread/runtime suites retain task/quota,
mapping/retirement, nested kernel and guarded-stack regressions.
The driver also rejects missing SSE2 explicitly and tests VZEROUPPER #UD on an
AVX-capable virtual CPU. `--disk` additionally executes the original static C
numeric example on private MinikFSv4 images, never a shared production disk.
This is a QEMU 1/2/4-CPU contract, not a physical-hardware certification or a
claim that arbitrary libc, Go/Rust toolchains or third-party software now works.

The pinned QEMU 7.2 TCG implementation
([upstream `fpu_helper.c`](https://github.com/qemu/qemu/blob/v7.2.0/target/i386/tcg/fpu_helper.c))
does not model the x87 FOP/FIP/FDP save/restore fields: it writes pointers as
zero and leaves FOP unwritten. The probe uses an actual FNOP plus a hardware
snapshot rather than mistaking synthetic bytes for saved state, and emits an
explicit unavailable diagnostic after numerical x87 instructions when these
fields stay zero. Their nonzero preservation is architecturally provided by
FXSAVE64/FXRSTOR64, but is **not validated on this emulator**. No fabricated
pointer/opcode state or kernel emulation workaround is introduced.
The actual unmasked x87 divide-by-zero test delivers vector 16. QEMU 7.2 TCG
does not deliver the tested unmasked SSE divide-by-zero #XM: the probe explicitly
reports that limitation and instead verifies infinity, MXCSR exception flags
and preservation across a yield. On an implementation delivering #XM, it
requires vector 19 retirement. CR4.OSXMMEXCPT is enabled in either case; no
guest exception is suppressed or emulated by the kernel.
