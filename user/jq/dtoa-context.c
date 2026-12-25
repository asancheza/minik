/* Minik's single-thread executable context for upstream jq's dtoa API.
 * No pthread/TLS emulation: this object is private to the jq address space.
 * SPDX-License-Identifier: MIT
 */
#include <stdio.h>
#include <stdlib.h>
#include "jv_alloc.h"
#include "jv_dtoa.h"
#include "jv_dtoa_tsd.h"

static struct dtoa_context context;
static int initialized;

static void finish(void) {
    jvp_dtoa_context_free(&context);
}

struct dtoa_context *tsd_dtoa_context_get(void) {
    if (!initialized) {
        jvp_dtoa_context_init(&context);
        if (atexit(finish) != 0) {
            fprintf(stderr, "jq: cannot register dtoa finalizer\n");
            abort();
        }
        initialized = 1;
    }
    return &context;
}
