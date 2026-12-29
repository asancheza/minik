/* SPDX-License-Identifier: MIT */
#include "platform.h"
#include <errno.h>
#include <minik.h>
#include <stdint.h>
#include <stdio.h>
#include <unistd.h>

static unsigned long saved_mode;
static int entered;
extern long minik_c_syscall(unsigned long, unsigned long, unsigned long,
                           unsigned long, unsigned long);
int editor_write_all(int fd, const void *data, size_t size) {
    const unsigned char *bytes = data;
    while (size) {
        ssize_t count = write(fd, bytes, size);
        if (count < 0) return -1;
        if (count == 0) { errno = EIO; return -1; }
        bytes += count;
        size -= count;
    }
    return 0;
}
int editor_terminal_enter(void) {
    if (entered) return 0;
    if (!isatty(0) || !isatty(1)) { errno = ENOTTY; return -1; }
    if (minik_terminal_get_mode(&saved_mode) < 0 ||
        minik_terminal_set_mode(0) < 0) return -1;
    entered = 1;
    return 0;
}
int editor_terminal_leave(void) {
    if (!entered) return 0;
    if (minik_terminal_set_mode(saved_mode) < 0) return -1;
    entered = 0;
    return 0;
}
int editor_terminal_read(unsigned char *byte, int timeout_ms) {
    if (!entered) { errno = ENOTTY; return -1; }
    ssize_t count = timeout_ms < 0 ? read(0, byte, 1) :
        minik_terminal_read(0, byte, 1, (unsigned)timeout_ms);
    if (count < 0 && errno == EAGAIN) return 0;
    if (count == 0) { errno = EIO; return -1; }
    return (int)count;
}
int editor_terminal_delay(int milliseconds) {
    if (milliseconds < 0 || milliseconds > 60000) {
        errno = EINVAL;
        return -1;
    }
    return minik_sleep_ms((unsigned)milliseconds);
}
static int cursor_position(int *row, int *col) {
    unsigned char byte;
    int numbers[2] = {0, 0}, state = 0, field = 0, digits = 0;
    long started = minik_c_syscall(66, 0, 0, 0, 0);
    if (started < 0) return -1;
    if (editor_write_all(1, "\x1b[6n", 4) < 0) return -1;
    /* Polls do not consume response bytes. Keep independent input, idle-poll
     * and monotonic deadline bounds, including time spent receiving bytes. */
    for (int received = 0, idle = 0; received < 24 && idle < 24;) {
        long now = minik_c_syscall(66, 0, 0, 0, 0);
        if (now < 0) return -1;
        unsigned long elapsed = (unsigned long)now - (unsigned long)started;
        if (elapsed >= 240) break;
        int timeout = elapsed > 230 ? (int)(240 - elapsed) : 10;
        int result = editor_terminal_read(&byte, timeout);
        if (result < 0) return -1;
        now = minik_c_syscall(66, 0, 0, 0, 0);
        if (now < 0) return -1;
        if ((unsigned long)now - (unsigned long)started >= 240) break;
        if (result == 0) { ++idle; continue; }
        ++received;
        if (state == 0 && byte == 27) { state = 1; continue; }
        if (state == 1 && byte == '[') { state = 2; continue; }
        if (state == 2 && byte >= '0' && byte <= '9' && digits < 4) {
            numbers[field] = numbers[field] * 10 + byte - '0';
            ++digits;
            continue;
        }
        if (state == 2 && byte == ';' && field == 0 && digits) {
            field = 1; digits = 0; continue;
        }
        if (state == 2 && byte == 'R' && field == 1 && digits &&
            numbers[0] > 0 && numbers[1] > 0) {
            *row = numbers[0]; *col = numbers[1]; return 0;
        }
        errno = EINVAL;
        return -1;
    }
    errno = EAGAIN;
    return -1;
}
int editor_terminal_size(int *rows, int *cols) {
    if (!entered) { errno = ENOTTY; return -1; }
    /* Only a real PTY implements the read-only foreground-group query.
     * Console/UART size metadata may describe the framebuffer, not its peer. */
    if (minik_c_syscall(279, 1, 1, 0, 0) >= 0) {
        struct {
            uint16_t rows, cols, xpixel, ypixel;
        } size;
        _Static_assert(sizeof(size) == 8, "native WinSize");
        if (minik_c_syscall(277, 1, (uintptr_t)&size, 0, 0) < 0) return -1;
        *rows = size.rows;
        *cols = size.cols;
    } else {
        int row, col, result, error;
        char restore[32];
        if (errno != ENOTSUP) return -1;
        if (cursor_position(&row, &col) < 0) return -1;
        if (editor_write_all(1, "\x1b[9999;9999H", 12) < 0) return -1;
        result = cursor_position(rows, cols);
        error = errno;
        int size = snprintf(restore, sizeof(restore), "\x1b[%d;%dH", row, col);
        if (size < 0 || (size_t)size >= sizeof(restore)) {
            errno = EOVERFLOW;
            return -1;
        }
        if (editor_write_all(1, restore, (size_t)size) < 0) return -1;
        if (result < 0) { errno = error; return -1; }
    }
    if (*rows < 5 || *cols < 20 || *rows > 9999 || *cols > 9999) {
        errno = EOVERFLOW;
        return -1;
    }
    return 0;
}
