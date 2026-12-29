/* SPDX-License-Identifier: MIT
 * Deterministic host-only adapter tests, not evidence for Minik syscalls. */
#include <assert.h>
#include <errno.h>
#include <minik.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>
#include "../user/editors/platform.h"

static const char *responses[2], *input;
static unsigned queries, idle_polls, initial_idle_polls;
static unsigned reads, clock_calls, fail_read, fail_clock, byte_delay, fragment_idle;
static unsigned cases;
static unsigned long now_ms;
static unsigned long mode = 1;
static long foreground;
static int probe_error = ENOTSUP, size_error;
static unsigned probes, size_calls, writes, fail_write;
static uint16_t dimensions[4] = {24, 80, 0, 0};
static int expected_rows = 24, expected_cols = 80;
static char output[128];
static size_t output_size;
static const char *restore = "\x1b[8;1H";

long minik_c_syscall(unsigned long number, unsigned long a, unsigned long b,
                     unsigned long c, unsigned long d) {
    if (number == 279) {
        assert(a == 1 && b == 1 && c == 0 && d == 0);
        ++probes;
        if (probe_error) { errno = probe_error; return -1; }
        return foreground;
    }
    if (number == 277) {
        assert(a == 1 && b != 0 && c == 0 && d == 0 && probe_error == 0);
        ++size_calls;
        if (size_error) { errno = size_error; return -1; }
        memcpy((void *)b, dimensions, sizeof(dimensions));
        return 0;
    }
    assert(number == 66 && a == 0 && b == 0 && c == 0 && d == 0);
    if (++clock_calls == fail_clock) { errno = EIO; return -1; }
    return (long)now_ms;
}

int isatty(int fd) {
    return fd == 0 || fd == 1;
}

int minik_terminal_get_mode(unsigned long *saved) {
    *saved = mode;
    return 0;
}

int minik_terminal_set_mode(unsigned long value) {
    mode = value;
    return 0;
}

int minik_sleep_ms(unsigned milliseconds) {
    (void)milliseconds;
    return 0;
}

ssize_t write(int fd, const void *bytes, size_t size) {
    assert(fd == 1);
    if (++writes == fail_write) { errno = EIO; return -1; }
    assert(output_size + size < sizeof(output));
    memcpy(output + output_size, bytes, size);
    output_size += size;
    output[output_size] = '\0';
    if (size == 4 && memcmp(bytes, "\x1b[6n", 4) == 0) {
        assert(queries < 2);
        input = responses[queries++];
        idle_polls = initial_idle_polls;
    }
    return (ssize_t)size;
}

ssize_t minik_terminal_read(int fd, void *bytes, size_t size, unsigned timeout) {
    assert(fd == 0 && size == 1 && timeout > 0 && timeout <= 10);
    if (++reads == fail_read) { errno = EIO; return -1; }
    if (idle_polls) {
        --idle_polls;
    } else if (input && *input) {
        *(unsigned char *)bytes = (unsigned char)*input++;
        now_ms += byte_delay;
        idle_polls = fragment_idle;
        return 1;
    }
    now_ms += timeout;
    errno = EAGAIN;
    return -1;
}

static void check(const char *first, const char *second, unsigned idle, int error) {
    responses[0] = first;
    responses[1] = second;
    queries = 0;
    reads = clock_calls = 0;
    probes = size_calls = writes = 0;
    output_size = 0;
    output[0] = '\0';
    now_ms = 0;
    initial_idle_polls = idle;
    int rows = 0, columns = 0;
    ++cases;
    assert(editor_terminal_enter() == 0 && mode == 0);
    int result = editor_terminal_size(&rows, &columns);
    if (error) {
        if (result != -1 || errno != error)
            fprintf(stderr, "case %u: result=%d errno=%d expected=%d clock=%lu reads=%u\n",
                    cases, result, errno, error, now_ms, reads);
        assert(result == -1 && errno == error);
    } else {
        if (result != 0 || rows != expected_rows || columns != expected_cols)
            fprintf(stderr, "case %u: result=%d errno=%d grid=%dx%d clock=%lu reads=%u\n",
                    cases, result, errno, columns, rows, now_ms, reads);
        assert(result == 0 && rows == expected_rows && columns == expected_cols);
    }
    assert(probes == 1);
    if (probe_error != ENOTSUP) {
        assert(queries == 0 && writes == 0 && reads == 0 && clock_calls == 0);
        assert(size_calls == (probe_error == 0 ? 1u : 0u));
    } else {
        assert(size_calls == 0);
        if (!error) assert(queries == 2);
        if (queries == 2 && fail_write != 4) {
            size_t length = strlen(restore);
            assert(output_size >= length);
            assert(memcmp(output + output_size - length, restore, length) == 0);
        }
    }
    assert(editor_terminal_leave() == 0 && mode == 1);
}

int main(void) {
    probe_error = 0;
    check(NULL, NULL, 0, 0);
    probe_error = ENOTSUP;
    check("\x1b[8;1R", "\x1b[24;80R", 0, 0);
    byte_delay = 1;
    check("\x1b[8;1R", "\x1b[24;80R", 23, 0);
    fragment_idle = 1;
    check("\x1b[8;1R", "\x1b[24;80R", 0, 0);
    fragment_idle = 0;
    byte_delay = 2;
    check("\x1b[8;1R", "\x1b[24;80R", 23, EAGAIN);
    byte_delay = 0;
    check(NULL, NULL, 0, EAGAIN);
    check("\x1b[8;1R", NULL, 0, EAGAIN);
    check("\x1b[8;1R", "\x1b[24;xR", 0, EINVAL);
    restore = "\x1b[9999;9999H";
    check("\x1b[9999;9999R", "\x1b[24;80R", 0, 0);
    restore = "\x1b[8;1H";
    check("\x1b[10000;1R", NULL, 0, EINVAL);
    fail_read = 3;
    check("\x1b[8;1R", "\x1b[24;80R", 0, EIO);
    fail_read = 0;
    fail_clock = 1;
    check("\x1b[8;1R", "\x1b[24;80R", 0, EIO);
    fail_clock = 5;
    check("\x1b[8;1R", "\x1b[24;80R", 0, EIO);
    fail_clock = 0;
    fail_read = 8;
    check("\x1b[8;1R", "\x1b[24;80R", 0, EIO);
    fail_read = 0;
    for (fail_write = 1; fail_write <= 4; ++fail_write)
        check("\x1b[8;1R", "\x1b[24;80R", 0, EIO);
    fail_write = 0;
    expected_rows = 62;
    expected_cols = 172;
    check("\x1b[8;1R", "\x1b[62;172R", 0, 0);
    expected_rows = 24;
    expected_cols = 80;
    check("\x1b[8;1R", "\x1b[4;80R", 0, EOVERFLOW);
    check("\x1b[8;1R", "\x1b[24;19R", 0, EOVERFLOW);

    probe_error = 0;
    foreground = 37;
    dimensions[0] = expected_rows = 62;
    dimensions[1] = expected_cols = 172;
    check(NULL, NULL, 0, 0);
    dimensions[0] = expected_rows = 5;
    dimensions[1] = expected_cols = 20;
    check(NULL, NULL, 0, 0);
    dimensions[0] = expected_rows = 9999;
    dimensions[1] = expected_cols = 9999;
    check(NULL, NULL, 0, 0);
    dimensions[0] = expected_rows = 24;
    dimensions[1] = expected_cols = 80;
    const int errors[] = {EBADF, EIO, EACCES, EINVAL, ENOTTY};
    for (unsigned i = 0; i < sizeof(errors) / sizeof(errors[0]); ++i) {
        probe_error = errors[i];
        check(NULL, NULL, 0, errors[i]);
    }
    probe_error = 0;
    const int size_errors[] = {EBADF, EIO, ENOTSUP};
    for (unsigned i = 0; i < sizeof(size_errors) / sizeof(size_errors[0]); ++i) {
        size_error = size_errors[i];
        check(NULL, NULL, 0, size_errors[i]);
    }
    size_error = 0;
    const uint16_t invalid[][2] = {
        {0, 80}, {24, 0}, {4, 80}, {24, 19}, {10000, 80}, {24, 10000}
    };
    for (unsigned i = 0; i < sizeof(invalid) / sizeof(invalid[0]); ++i) {
        dimensions[0] = invalid[i][0];
        dimensions[1] = invalid[i][1];
        check(NULL, NULL, 0, EOVERFLOW);
    }
    printf("editor platform: %u production-C PTY/UART, bounds, errors and restoration cases passed\n",
           cases);
    return 0;
}
