/* SPDX-License-Identifier: MIT */
#ifndef MINIK_TMUX_SYS_UN_H
#define MINIK_TMUX_SYS_UN_H
#include <sys/socket.h>
struct sockaddr_un { sa_family_t sun_family; char sun_path[129]; };
#endif
