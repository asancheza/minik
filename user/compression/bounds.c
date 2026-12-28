/* SPDX-License-Identifier: MIT */
#include <unistd.h>
#include <errno.h>
#include "bounds.h"
static int input_fd = -1, output_fd = -1;
static unsigned long read_bytes, write_bytes;
ssize_t __real_read(int, void *, size_t);
ssize_t __real_write(int, const void *, size_t);

void compression_bounds(int input, int output) {
    input_fd = input;
    output_fd = output;
    read_bytes = write_bytes = 0;
}

ssize_t __wrap_read(int fd, void *buffer, size_t size) {
    if (fd != input_fd || !size) return __real_read(fd, buffer, size);
    if (read_bytes == 2097152UL) {
        unsigned char probe;
        ssize_t n = __real_read(fd, &probe, 1);
        if (n > 0) { errno = EFBIG; return -1; }
        return n;
    }
    if (size > 2097152UL - read_bytes) size = 2097152UL - read_bytes;
    ssize_t n = __real_read(fd, buffer, size);
    if (n > 0) read_bytes += (unsigned long)n;
    return n;
}

ssize_t __wrap_write(int fd, const void *buffer, size_t size) {
    if (fd != output_fd || !size) return __real_write(fd, buffer, size);
    if (size > 2097152UL - write_bytes) {
        errno = EFBIG;
        return -1;
    }
    ssize_t n = __real_write(fd, buffer, size);
    if (n > 0) write_bytes += (unsigned long)n;
    return n;
}
