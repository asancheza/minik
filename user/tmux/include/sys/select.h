/* SPDX-License-Identifier: MIT */
#ifndef MINIK_TMUX_SYS_SELECT_H
#define MINIK_TMUX_SYS_SELECT_H
#include <sys/time.h>
#define FD_SETSIZE 16
typedef struct { unsigned long bits; } fd_set;
#define FD_ZERO(s) ((s)->bits = 0)
#define FD_SET(n,s) ((s)->bits |= 1UL << (n))
#define FD_CLR(n,s) ((s)->bits &= ~(1UL << (n)))
#define FD_ISSET(n,s) (((s)->bits >> (n)) & 1)
int select(int, fd_set *restrict, fd_set *restrict, fd_set *restrict,
           struct timeval *restrict);
#endif
