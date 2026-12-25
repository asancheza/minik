/* SPDX-License-Identifier: MIT
 * Test-only real POSIX PTY adapter; never linked into a Minik artifact. */
#include "platform.h"
#include <errno.h>
#include <poll.h>
#include <stdio.h>
#include <sys/ioctl.h>
#include <termios.h>
#include <time.h>
#include <unistd.h>
static struct termios saved;
static int entered;
int editor_terminal_enter(void) {
    if (entered) return 0;
    if (tcgetattr(0, &saved) < 0) return -1;
    struct termios raw = saved;
    cfmakeraw(&raw);
    if (tcsetattr(0, TCSANOW, &raw) < 0) return -1;
    entered = 1;
    return 0;
}
int editor_terminal_leave(void) {
    if (!entered) return 0;
    if (tcsetattr(0, TCSANOW, &saved) < 0) return -1;
    entered = 0;
    return 0;
}
int editor_terminal_size(int *rows, int *cols) {
    struct winsize size;
    if (ioctl(0, TIOCGWINSZ, &size) < 0) return -1;
    *rows = size.ws_row; *cols = size.ws_col;
    return 0;
}
int editor_terminal_read(unsigned char *byte, int timeout_ms) {
    struct pollfd descriptor = {0, POLLIN, 0};
    int result = poll(&descriptor, 1, timeout_ms);
    if (result <= 0) return result;
    ssize_t count = read(0, byte, 1);
    if (!count) { errno = EIO; return -1; }
    return (int)count;
}
int editor_terminal_delay(int milliseconds) {
    struct timespec delay = {milliseconds / 1000, (milliseconds % 1000) * 1000000L};
    return nanosleep(&delay, NULL);
}
int editor_write_all(int fd, const void *data, size_t size) {
    const char *bytes = data;
    while (size) {
        ssize_t count = write(fd, bytes, size);
        if (count < 0) return -1;
        if (!count) { errno = EIO; return -1; }
        bytes += count; size -= count;
    }
    return 0;
}
