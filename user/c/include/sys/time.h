/* SPDX-License-Identifier: MIT */
#ifndef MINIK_SYS_TIME_H
#define MINIK_SYS_TIME_H
#include <time.h>
struct timeval { time_t tv_sec; long tv_usec; };
int gettimeofday(struct timeval *restrict, void *restrict);
#endif
