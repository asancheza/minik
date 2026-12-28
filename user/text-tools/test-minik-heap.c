/* SPDX-License-Identifier: MIT */
#include <errno.h>
#include <stddef.h>
#include <stdio.h>

/* Host backend for the real user/c/memory.c, mirroring ALLOC_PAGES count bounds. */
static _Alignas(4096) unsigned char arena[384 * 4096];
static size_t used;

void *minik_c_pages(size_t count)
{
    if (!count || count > 64) {
        errno = EINVAL;
        fprintf(stderr, "native heap: request=%zu pages, errno=%d\n", count, errno);
        return NULL;
    }
    if (count > 384 - used) {
        errno = ENOMEM;
        return NULL;
    }
    void *result = arena + used * 4096;
    used += count;
    return result;
}
