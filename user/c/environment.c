/* SPDX-License-Identifier: MIT */
#include <errno.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

typedef struct { unsigned long count, used; char bytes[1280]; } env_vector_legacy;
typedef struct { unsigned long count, used; char bytes[3072]; } env_vector;
_Static_assert(sizeof(env_vector_legacy) == 1296, "legacy environment ABI");
_Static_assert(sizeof(env_vector) == 3088, "extended environment ABI");
static env_vector env;
static char *entries[17];
char **environ = entries;
static int initialized;
static int extended;
extern long minik_c_syscall(unsigned long, unsigned long, unsigned long,
                           unsigned long, unsigned long);
static int refresh(void) {
    env_vector next = {0};
    int saved_errno = errno, next_extended = 1;
    if (minik_c_syscall(297, (uintptr_t)&next, 0, 0, 0) < 0) {
        if (errno != EINVAL) {
            if (errno == EFBIG) errno = E2BIG;
            return -1;
        }
        env_vector_legacy legacy;
        if (minik_c_syscall(149, (uintptr_t)&legacy, 0, 0, 0) < 0) {
            if (errno == EFBIG) errno = E2BIG;
            return -1;
        }
        if (legacy.count > 8 || legacy.used > sizeof(legacy.bytes)) {
            errno = EIO; return -1;
        }
        next.count = legacy.count;
        next.used = legacy.used;
        memcpy(next.bytes, legacy.bytes, legacy.used);
        next_extended = 0;
        errno = saved_errno;
    }
    if (next.count > (next_extended ? 16UL : 8UL) || next.used > sizeof(next.bytes)) {
        errno = EIO; return -1;
    }
    size_t off = 0;
    for (size_t i = 0; i < next.count; ++i) {
        size_t len = strnlen(next.bytes + off, next.used - off);
        char *equal = memchr(next.bytes + off, '=', len);
        size_t key = equal ? (size_t)(equal - (next.bytes + off)) : 0;
        if (len == next.used - off || !key ||
            key > (next_extended ? 32UL : 16UL) || len - key - 1 > 128) {
            errno = EIO; return -1;
        }
        off += len + 1;
    }
    if (off != next.used) { errno = EIO; return -1; }
    env = next;
    off = 0;
    for (size_t i = 0; i < env.count; ++i) {
        entries[i] = env.bytes + off; off += strlen(entries[i]) + 1;
    }
    entries[env.count] = NULL;
    initialized = 1;
    extended = next_extended;
    return 0;
}
int minik_c_environment(void) { return refresh(); }
char *getenv(const char *name) {
    if (!name || !*name || strchr(name, '=')) { errno = EINVAL; return NULL; }
    if (!initialized && refresh() < 0) return NULL;
    size_t len = strlen(name);
    for (char **p = environ; p && *p; ++p)
        if (!strncmp(*p, name, len) && (*p)[len] == '=') return *p + len + 1;
    return NULL;
}
int setenv(const char *name, const char *value, int overwrite) {
    if (!name || !*name || strchr(name, '=') || !value) { errno = EINVAL; return -1; }
    size_t n = strlen(name), v = strlen(value);
    if (n > 32 || v > 128) { errno = E2BIG; return -1; }
    if (!initialized && refresh() < 0) return -1;
    if (!extended && n > 16) { errno = E2BIG; return -1; }
    if (!overwrite && getenv(name)) return 0;
    if (minik_c_syscall(extended ? 298 : 150, (uintptr_t)name, n, (uintptr_t)value, v) < 0) {
        if (errno == EFBIG) errno = E2BIG;
        return -1;
    }
    return refresh();
}
int unsetenv(const char *name) {
    if (!name || !*name || strchr(name, '=')) { errno = EINVAL; return -1; }
    size_t n = strlen(name);
    if (n > 32) { errno = E2BIG; return -1; }
    if (!initialized && refresh() < 0) return -1;
    if (!extended && n > 16) { errno = E2BIG; return -1; }
    if (minik_c_syscall(extended ? 298 : 151, (uintptr_t)name, n, 0, 0) < 0) {
        if (errno == EFBIG) errno = E2BIG;
        return -1;
    }
    return refresh();
}
