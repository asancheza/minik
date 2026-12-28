/* SPDX-License-Identifier: MIT */
/* Host-only descriptor/page shim; never linked into a Minik executable. */
#define test_read short_read
#define test_write short_write
#define test_close host_close
#include "../../tools/c-runtime-host.c"
#undef test_read
#undef test_write
#undef test_close
#include <stdlib.h>
static unsigned long read_count, write_count;
ssize_t test_read(int fd, void *buffer, size_t size) {
    if (getenv("COMPRESSION_FAIL_READ") && read_count >= 16) {
        test_errno = EIO;
        return -1;
    }
    ssize_t result = short_read(fd, buffer, size);
    if (result > 0) read_count += (unsigned long)result;
    return result;
}
ssize_t test_write(int fd, const void *buffer, size_t size) {
    if (fd != 2 && getenv("COMPRESSION_FAIL_WRITE") && write_count >= 16) {
        test_errno = EIO;
        return -1;
    }
    ssize_t result = short_write(fd, buffer, size);
    if (fd != 2 && result > 0) write_count += (unsigned long)result;
    return result;
}
int test_close(int fd) {
    int result = host_close(fd);
    if (result == 0 && getenv("COMPRESSION_FAIL_CLOSE")) {
        test_errno = EIO;
        return -1;
    }
    return result;
}
int test_unlink(const char *path) {
    int result = unlink(path);
    if (result < 0) test_errno = errno;
    return result;
}
int test_mkdir(const char *path, unsigned mode) {
    int result = mkdir(path, mode);
    if (result < 0) test_errno = errno;
    return result;
}
_Noreturn void test_exit(int status) { _Exit(status); }
_Noreturn void test_abort(void) { abort(); }
