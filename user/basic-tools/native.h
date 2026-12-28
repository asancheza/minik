/* SPDX-License-Identifier: MIT */
#ifndef BASIC_NATIVE_H
#define BASIC_NATIVE_H
#include <sys/types.h>
#include <time.h>
int basic_canexec(const char *);
pid_t basic_spawn(char *const []);
int basic_wait(pid_t);
int basic_clearenv(void);
size_t basic_date_format(char *, size_t, const char *, const struct tm *, time_t);
#endif
