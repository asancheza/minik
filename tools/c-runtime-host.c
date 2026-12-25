/* SPDX-License-Identifier: MIT */
/* Host-only native-page and descriptor shim. Never linked into guest binaries. */
#include <errno.h>
#include <fcntl.h>
#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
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
