/* SPDX-License-Identifier: MIT */
#ifndef MINIK_EDITOR_PLATFORM_H
#define MINIK_EDITOR_PLATFORM_H
#include <stddef.h>
/* These are editor-local operations, not POSIX termios emulation.
 * read: 1 byte, 0 deadline, -1 error/EOF (errno distinguishes the cause). */
int editor_terminal_enter(void);
int editor_terminal_leave(void);
int editor_terminal_size(int *rows, int *cols);
int editor_terminal_read(unsigned char *byte, int timeout_ms);
int editor_terminal_delay(int milliseconds);
int editor_write_all(int fd, const void *data, size_t size);
#endif
