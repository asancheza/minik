/* SPDX-License-Identifier: MIT */
#ifndef MINIK_C_H
#define MINIK_C_H
#include <sys/types.h>
#define MINIK_PATH_MAX 128
#define MINIK_ARGS_MAX 256
#define MINIK_ARGC_MAX 128
/* Native raw command string, not shell syntax or an exec argument vector. */
pid_t minik_spawn(const char *command);
pid_t minik_spawn_io(const char *command, const int stdio[3]);
int minik_cancel(pid_t pid);
int minik_yield(void);
int minik_terminal_get_mode(unsigned long *);
int minik_terminal_set_mode(unsigned long);
ssize_t minik_terminal_read(int, void *, size_t, unsigned);
int minik_sleep_ms(unsigned);
size_t minik_heap_pages(void);
size_t minik_heap_live_bytes(void);
size_t minik_heap_peak_bytes(void);
#endif
