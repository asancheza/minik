/* SPDX-License-Identifier: MIT */
#ifndef MINIK_TMUX_STDIO_H
#define MINIK_TMUX_STDIO_H
#include_next <stdio.h>
int fseeko(FILE *, off_t, int);
off_t ftello(FILE *);
int sscanf(const char *restrict, const char *restrict, ...);
int vsscanf(const char *restrict, const char *restrict, va_list);
#endif
