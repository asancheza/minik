/* SPDX-License-Identifier: MIT */
/* Host-only native-page and descriptor shim. Never linked into guest binaries. */
#define _DEFAULT_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>
int test_errno;
static _Alignas(4096) unsigned char arena[384 * 4096];
size_t test_page_count;
void *minik_c_pages(size_t count) {
    if (count > 384 - test_page_count) { test_errno = ENOMEM; return NULL; }
    void *out = arena + test_page_count * 4096;
    test_page_count += count;
    return out;
}
int test_open(const char *path, int flags, ...) {
    int fd = open(path, flags, 0644);
    if (fd < 0) test_errno = errno;
    return fd;
}
int test_close(int fd) { int r = close(fd); if (r < 0) test_errno = errno; return r; }
int test_dup2(int from, int to) { int r = dup2(from, to); if (r < 0) test_errno = errno; return r; }
ssize_t test_read(int fd, void *p, size_t n) {
    /* Deliberately exercise short successful I/O. */
    ssize_t r = read(fd, p, n > 7 ? 7 : n);
    if (r < 0) test_errno = errno;
    return r;
}
ssize_t test_write(int fd, const void *p, size_t n) {
    ssize_t r = write(fd, p, n > 5 ? 5 : n);
    if (r < 0) test_errno = errno;
    return r;
}
long test_lseek(int fd, long offset, int whence) {
    long r = lseek(fd, offset, whence); if (r < 0) test_errno = errno; return r;
}
void test_perror(const char *s) { errno = test_errno; perror(s); }
char *test_getcwd(char *p, size_t n) {
    char *r = getcwd(p, n); if (!r) test_errno = errno; return r;
}
struct test_stat_record {
    unsigned long ino;
    long size;
    unsigned mode, uid, gid;
};
int test_stat(const char *path, struct test_stat_record *out) {
    struct stat info;
    if (stat(path, &info) < 0) { test_errno = errno; return -1; }
    *out = (struct test_stat_record){info.st_ino, info.st_size, info.st_mode, info.st_uid, info.st_gid};
    return 0;
}
static char vars[8][146] = {"PATH=/bin", "EMPTY="};
static size_t var_count = 2;
long minik_c_syscall(unsigned long number, unsigned long a, unsigned long b,
                     unsigned long c, unsigned long d) {
    /* Model a legacy kernel: unknown extended-environment calls return EINVAL. */
    if (number == 297 || number == 298) { test_errno = EINVAL; return -1; }
    if (number == 64) return 1735689600;
    if (number == 65) {
        if (getentropy((void *)a, b) < 0) { test_errno = errno; return -1; }
        return b;
    }
    if (number == 149) {
        struct { unsigned long count, used; char bytes[1280]; } *v = (void *)a;
        v->count = var_count; v->used = 0;
        for (size_t i = 0; i < var_count; ++i) {
            size_t n = strlen(vars[i]) + 1;
            memcpy(v->bytes + v->used, vars[i], n); v->used += n;
        }
        return 0;
    }
    if (number == 150 || number == 151) {
        size_t i;
        for (i = 0; i < var_count; ++i)
            if (!strncmp(vars[i], (char *)a, b) && vars[i][b] == '=') break;
        if (number == 151) {
            if (i < var_count) {
                memmove(vars[i], vars[i + 1], (var_count - i - 1) * sizeof(vars[0]));
                --var_count;
            }
            return 0;
        }
        if (i == 8) { test_errno = ENOMEM; return -1; }
        if (i == var_count) ++var_count;
        memcpy(vars[i], (void *)a, b); vars[i][b] = '=';
        memcpy(vars[i] + b + 1, (void *)c, d); vars[i][b + d + 1] = 0;
        return 0;
    }
    test_errno = ENOTSUP; return -1;
}
