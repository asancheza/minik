/* SPDX-License-Identifier: MIT */
#ifndef MINIK_TEXT_WCHAR_H
#define MINIK_TEXT_WCHAR_H
#include <stddef.h>
#include <stdint.h>
typedef unsigned int wint_t;
typedef struct { unsigned int state; } mbstate_t;
#define WEOF UINT32_MAX
#undef MB_LEN_MAX
#define MB_LEN_MAX 1
int mbtowc(wchar_t *, const char *, size_t);
size_t wcslen(const wchar_t *);
#endif
