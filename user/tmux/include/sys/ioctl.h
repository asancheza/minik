/* SPDX-License-Identifier: MIT */
#ifndef MINIK_TMUX_SYS_IOCTL_H
#define MINIK_TMUX_SYS_IOCTL_H
struct winsize { unsigned short ws_row, ws_col, ws_xpixel, ws_ypixel; };
#define TIOCGWINSZ 1
#define TIOCSWINSZ 2
#define FIONREAD 3
#define FIONBIO 4
int ioctl(int, unsigned long, ...);
#endif
