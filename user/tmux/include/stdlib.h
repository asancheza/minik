/* SPDX-License-Identifier: MIT */
#ifndef MINIK_TMUX_STDLIB_H
#define MINIK_TMUX_STDLIB_H
#include_next <stdlib.h>
/* This application port selects the explicit UTF-8 codec, not locale switching. */
#define MB_CUR_MAX 4
int mbtowc(wchar_t *, const char *, size_t);
int wctomb(char *, wchar_t);
int system(const char *);
#endif
