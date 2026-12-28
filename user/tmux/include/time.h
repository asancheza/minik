/* SPDX-License-Identifier: MIT */
#ifndef MINIK_TMUX_TIME_H
#define MINIK_TMUX_TIME_H
#include_next <time.h>
typedef int clockid_t;
struct timespec { time_t tv_sec; long tv_nsec; };
#define CLOCK_REALTIME 0
#define CLOCK_MONOTONIC 1
int clock_gettime(clockid_t, struct timespec *);
int clock_getres(clockid_t, struct timespec *);
char *ctime(const time_t *);
char *ctime_r(const time_t *, char *);
#endif
