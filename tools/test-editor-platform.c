/* SPDX-License-Identifier: MIT
 * Deterministic host-only adapter tests, not evidence for Minik syscalls. */
#include <assert.h>
#include <errno.h>
#include <minik.h>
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

long minik_c_syscall(unsigned long number, unsigned long a, unsigned long b,
                     unsigned long c, unsigned long d) {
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
        if (result != 0 || rows != 24 || columns != 80 || queries != 2)
            fprintf(stderr, "case %u: result=%d errno=%d grid=%dx%d clock=%lu reads=%u\n",
                    cases, result, errno, columns, rows, now_ms, reads);
        assert(result == 0 && rows == 24 && columns == 80 && queries == 2);
    }
    assert(editor_terminal_leave() == 0 && mode == 1);
}

int main(void) {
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
    check("\x1b[9999;9999R", "\x1b[24;80R", 0, 0);
    check("\x1b[10000;1R", NULL, 0, EINVAL);
    fail_read = 3;
    check("\x1b[8;1R", "\x1b[24;80R", 0, EIO);
    fail_read = 0;
    fail_clock = 1;
    check("\x1b[8;1R", "\x1b[24;80R", 0, EIO);
    fail_clock = 5;
    check("\x1b[8;1R", "\x1b[24;80R", 0, EIO);
    puts("editor platform: delayed/fragmented DSR, byte/deadline bounds and errors passed");
    return 0;
}
