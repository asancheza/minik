# Selected sbase sources

Upstream: https://git.suckless.org/sbase

Pinned commit: `52f075d1fbaea818ae220cf90f800cde38d7fe44`

Only wc, sort, their headers and supporting library sources are vendored.
The upstream LICENSE and per-file notices are retained. Minik builds the
executables as `c-wc` and `c-sort`, disk-only, using its own static C runtime.
The build does not use Linux libc, Linux headers or Linux syscalls.

Adaptations: util.h omits unused regex declarations (these selected programs
do not use regex); getlines checks input errors instead of sorting a silently
truncated input; sort closes a distinct output file and checks read errors in
check mode. The original commands, UTF-8 tables, options and algorithms remain.
The stream UTF decoder preserves a non-continuation lookahead byte using
ungetc and marks an incomplete EOF sequence as Runeerror; check-mode sort
handles an empty input preceding a nonempty file. Its reallocarray symbol
is namespaced to avoid collision with the shared runtime implementation.

Numeric sort needs the merged kernel's per-task x87/SSE2 support. The runtime
uses C-locale binary64 conversion, not a correctly-rounded decimal conversion.
Heap pages are retained for reuse until process exit, capped at 384 pages
(1536 KiB), within—not in addition to—the native 512-owned-frame limit.
