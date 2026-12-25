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
#endif
