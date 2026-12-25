/* SPDX-License-Identifier: MIT */
#ifndef MINIK_SYS_WAIT_H
#define MINIK_SYS_WAIT_H
#include <sys/types.h>
#define WNOHANG 1
#define WIFEXITED(status) (((status) & 255) == 0)
#define WEXITSTATUS(status) (((status) >> 8) & 255)
pid_t waitpid(pid_t pid, int *status, int options);
#endif
