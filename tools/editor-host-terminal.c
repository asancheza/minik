/* SPDX-License-Identifier: MIT
 * Test-only real POSIX PTY adapter; never linked into a Minik artifact. */
#include <minik.h>
#include <errno.h>
#include <poll.h>
#include <stdio.h>
#include <string.h>
#include <sys/ioctl.h>
#include <termios.h>
#include <time.h>
#include <unistd.h>
static struct termios saved;
long minik_c_syscall(unsigned long number, unsigned long a, unsigned long b,
                     unsigned long c, unsigned long d) {
#ifdef MINIK_EDITOR_HOST_PTY
    if (number == 279 && b == 1 && c == 0 && d == 0)
        return tcgetpgrp((int)a);
    if (number == 277 && b != 0 && c == 0 && d == 0) {
        struct winsize size;
        _Static_assert(sizeof(size) == 8, "native WinSize");
        if (ioctl((int)a, TIOCGWINSZ, &size) < 0) return -1;
        memcpy((void *)b, &size, sizeof(size));
        return 0;
    }
#endif
    if (number != 66 || a || b || c || d) { errno = ENOTSUP; return -1; }
    struct timespec now;
    if (clock_gettime(CLOCK_MONOTONIC, &now) < 0) return -1;
    return now.tv_sec * 1000 + now.tv_nsec / 1000000;
}
int minik_terminal_get_mode(unsigned long *mode) {
    if (tcgetattr(0, &saved) < 0) return -1;
    unsigned int state = saved.c_lflag & (ICANON | ECHO);
    if (state != 0 && state != (ICANON | ECHO)) {
        errno = ENOTSUP; return -1;
    }
    *mode = state ? 1 : 0;
    return 0;
}
int minik_terminal_set_mode(unsigned long mode) {
    if (mode > 1) { errno = EINVAL; return -1; }
    struct termios state = saved;
    if (mode == 0) cfmakeraw(&state);
    return tcsetattr(0, TCSANOW, &state);
}
ssize_t minik_terminal_read(int fd, void *buffer, size_t length, unsigned timeout_ms) {
    struct pollfd descriptor = {fd, POLLIN, 0};
    int result = poll(&descriptor, 1, (int)timeout_ms);
    if (result < 0) return -1;
    if (result == 0) { errno = EAGAIN; return -1; }
    return read(fd, buffer, length);
}
int minik_sleep_ms(unsigned milliseconds) {
    struct timespec delay = {milliseconds / 1000, (milliseconds % 1000) * 1000000L};
    return nanosleep(&delay, NULL);
}
