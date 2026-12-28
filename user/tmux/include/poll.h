/* SPDX-License-Identifier: MIT */
#ifndef MINIK_TMUX_POLL_H
#define MINIK_TMUX_POLL_H
typedef unsigned long nfds_t;
struct pollfd { int fd; short events, revents; };
#define POLLIN 1
#define POLLOUT 2
#define POLLHUP 4
#define POLLERR 8
#define POLLNVAL 16
int poll(struct pollfd *, nfds_t, int);
#endif
