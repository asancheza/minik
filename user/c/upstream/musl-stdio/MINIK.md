# Pinned binary64 floating formatting

Source: musl 1.2.5, commit `0784374d561435f7c787a555aeab8ede699ed298`.
Upstream: https://git.musl-libc.org/cgit/musl/
Mirror: https://github.com/ifduyue/musl/tree/0784374d561435f7c787a555aeab8ede699ed298
The mirror commit API confirms the full SHA and release 1.2.5.
`vfprintf.c` and COPYRIGHT are retained unchanged; SHA-256 is in SHA256SUMS.
The retained source is provenance only, not a compiled replacement libc.

`../../format-fp.inc` extracts only `fmt_fp`'s decimal algorithm. It uses
`double`, DBL constants and Minik's existing `frexp` instead of long double,
LDBL constants and `frexpl`. IEEE binary64 and binary64 expression evaluation
are compile-time requirements. The unused hexadecimal branch is removed.
Unsigned comparisons and a mask are made explicit for warning-clean compilation.
Output and padding call the existing counted, truncating, failure-aware Minik
writer; neither musl FILE fields nor musl stdio/allocation/syscalls are used.

`%e/%E/%f/%F/%g/%G` accept default or `l` length, flags, literal/star width and
precision. Negative star precision means omitted precision. `%L`, `%a/%A` and
`%n` return `-1`/`ENOTSUP`. Precision above `INT_MAX - 2*DBL_MAX_EXP - 64`
returns `-1`/`EOVERFLOW` before arithmetic; smaller precision is not capped or
silently shortened. Conversion uses a fixed binary64 digit array, no heap, and
704 bytes in GCC 12's optimized `format` stack frame, well below the unchanged
64 KiB task stack. The existing output-count and stream-error checks remain.

The x86-64 differential probe compares 2,144 value/format/precision fixtures
at six capacities with host snprintf, including precision 1,100, subnormals,
negative zero, ties, NaN/Inf, scientific/general switches and star flags.
Actual Minik FILE output and failure propagation are separately exercised.
glibc loses alternate-form trailing zeros on some exponent-carry `%#g`
rounding cases: `snprintf("%#g", 999999.5)` produces `1.e+06` in the tested
glibc, versus musl's `1.00000e+06`. The latter retains the specified six
significant digits; an explicit expected-result test covers it. Alternate
general-format carry inputs are therefore not treated as glibc differential
oracles. Ordinary `%g` carry inputs remain in the differential matrix.
Host tests are not guest execution or FPU context-isolation evidence.
