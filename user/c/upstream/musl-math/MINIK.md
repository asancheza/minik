# Pinned portable binary64 math

Source: musl 1.2.5, commit `0784374d561435f7c787a555aeab8ede699ed298`.
Upstream: https://git.musl-libc.org/cgit/musl/
Retrieved from the corresponding tag in https://github.com/ifduyue/musl.

Only `src/math/pow.c`, its log/exp tables and four arithmetic exception helpers
are included. COPYRIGHT and upstream per-file MIT notices are retained.
No musl allocation, stdio, syscall, startup or general-purpose headers are used.

The pow algorithm and tables are unchanged. The private `libm.h` selects only
the needed binary64 bit casts, volatile evaluation barriers, branch prediction
and helper declarations from musl's internal header; private `features.h`
provides hidden symbol visibility. The build renames upstream `pow` to
`minik_math_pow`. Minik's public wrapper uses the correctly-rounded SSE2 square
root for positive x with exponent exactly 0.5, and supplies process-global errno
for finite domain/range errors. The square-root identity avoids the portable
pow's one-ULP error at sqrt(DBL_MAX); no case-specific expected values are used
at runtime. There is no FMA/AVX requirement, signaling-NaN or
full floating-point-environment API claim.

The same exact commit supplies unchanged `sin`, `cos`, `atan`, `atan2`,
`__sin`, `__cos`, `__rem_pio2` and `__rem_pio2_large`. Their Sun/FreeBSD notices
are retained. SHA256SUMS records the added originals. The private support header
adds upstream word extraction, evaluation barriers and reducer declarations;
the algorithms use Minik's existing `fabs`, `floor` and `scalbn`. Full
multiword pi/2 reduction handles large binary64 arguments, not x87 `fsin`.
The build suppresses upstream parenthesis warnings and GCC's false-positive
`fq[0]` maybe-uninitialized warning only for the large reducer; its supported
positive term count populates `fq` before compression. Host fixtures compare
signed zeros, subnormals, pi/2 neighbors, infinities/NaNs, DBL_MAX and large
arguments against host libm within two ULP, including all atan2 quadrants.
These are bounded accuracy checks, not universal correctly-rounded claims.

This replaces `exp2(y * log2(x))`, which loses precision through an intermediate
binary64 logarithm/product. Twelve exact binary64 cases, computed with
160-digit decimal arithmetic, are shared by host and native tests, including
adjacent values around sqrt(9), huge exponents near 1, large and subnormal
values. Upstream documents a worst-case error around 0.54 ULP; do not claim
universal correctly-rounded pow from passing these cases.
