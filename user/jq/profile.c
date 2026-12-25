/* SPDX-License-Identifier: MIT */
#include <minik.h>
#include <stdio.h>
#include <stdlib.h>

_Noreturn void __real_exit(int);
_Noreturn void __real_abort(void);

static void report(void) {
    fprintf(stderr, "MINIK-JQ-MEMORY pages=%zu live=%zu peak=%zu\n",
            minik_heap_pages(), minik_heap_live_bytes(), minik_heap_peak_bytes());
}

_Noreturn void __wrap_exit(int status) {
    report();
    __real_exit(status);
}

_Noreturn void __wrap_abort(void) {
    report();
    __real_abort();
}
