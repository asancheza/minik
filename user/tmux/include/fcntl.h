/* SPDX-License-Identifier: MIT */
#ifndef MINIK_TMUX_FCNTL_H
#define MINIK_TMUX_FCNTL_H
#include_next <fcntl.h>
#define F_DUPFD 0
#define F_GETFD 1
#define F_SETFD 2
#define F_GETFL 3
#define F_SETFL 4
#define FD_CLOEXEC 1
int fcntl(int, int, ...);
#endif
