/* SPDX-License-Identifier: MIT */
/* Host-only environment record fixtures; never part of a guest binary. */
#include <assert.h>
#include <errno.h>
#include <minik-pty.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
int errno;
int minik_c_environment(void);
static struct minik_env_vector_ext state;
static int legacy, too_large;
static unsigned legacy_reads, updates;

long minik_c_syscall(unsigned long id, unsigned long a, unsigned long b,
                     unsigned long c, unsigned long d) {
    if (id == 297) {
        assert(!b && !c && !d);
        if (legacy || too_large) { errno = legacy ? EINVAL : EFBIG; return -1; }
        *(struct minik_env_vector_ext *)a = state;
        return 0;
    }
    if (id == 149) {
        struct minik_env_vector *out = (void *)a;
        ++legacy_reads;
        assert(!b && !c && !d && state.count <= 8 && state.used <= sizeof(out->bytes));
        out->count = state.count;
        out->used = state.used;
        memcpy(out->bytes, state.bytes, state.used);
        return 0;
    }
    assert(id == 298);
    ++updates;
    struct minik_env_vector_ext next = {0};
    const char *name = (void *)a, *value = (void *)c;
    size_t off = 0;
    for (size_t i = 0; i < state.count; ++i) {
        char *entry = (char *)state.bytes + off;
        size_t length = strlen(entry);
        if (strncmp(entry, name, b) || entry[b] != '=') {
            memcpy(next.bytes + next.used, entry, length + 1);
            next.used += length + 1;
            ++next.count;
        }
        off += length + 1;
    }
    if (value) {
        if (next.count == 16) { errno = EFBIG; return -1; }
        memcpy(next.bytes + next.used, name, b);
        next.bytes[next.used + b] = '=';
        memcpy(next.bytes + next.used + b + 1, value, d);
        next.bytes[next.used + b + 1 + d] = 0;
        next.used += b + d + 2;
        ++next.count;
    } else assert(!d);
    state = next;
    return 0;
}
int main(void) {
    legacy = 1;
    state.count = 1; state.used = 4;
    memcpy(state.bytes, "A=1", 4);
    errno = EAGAIN;
    assert(minik_c_environment() == 0 && errno == EAGAIN && legacy_reads == 1);
    assert(!strcmp(getenv("A"), "1"));
    assert(setenv("TERM_PROGRAM_VERSION", "3.5a", 1) == -1 && errno == E2BIG && !updates);

    legacy = 0;
    assert(minik_c_environment() == 0);
    assert(setenv("TERM_PROGRAM_VERSION", "3.5a", 1) == 0);
    assert(!strcmp(getenv("TERM_PROGRAM_VERSION"), "3.5a"));
    assert(setenv("TERM_PROGRAM_VERSION", "other", 0) == 0);
    assert(!strcmp(getenv("TERM_PROGRAM_VERSION"), "3.5a"));
    assert(setenv("EMPTY", "", 1) == 0 && getenv("EMPTY") && !*getenv("EMPTY"));
    assert(unsetenv("EMPTY") == 0 && !getenv("EMPTY"));

    memset(&state, 0, sizeof(state));
    for (unsigned i = 0; i < 16; ++i) {
        int length = snprintf((char *)state.bytes + state.used,
            sizeof(state.bytes) - state.used, "KEY_%02u=%u", i, i);
        assert(length > 0);
        state.used += length + 1; ++state.count;
    }
    assert(minik_c_environment() == 0 && !strcmp(getenv("KEY_15"), "15"));
    unsigned reads = legacy_reads;
    assert(setenv("EXTRA", "x", 1) == -1 && errno == E2BIG && state.count == 16);
    too_large = 1;
    assert(minik_c_environment() == -1 && errno == E2BIG && legacy_reads == reads);
    too_large = 0;
    state.count = 17;
    assert(minik_c_environment() == -1 && errno == EIO && legacy_reads == reads);
    puts("PASS C environment: bounded extended/legacy native-record fixtures");
    return 0;
}
