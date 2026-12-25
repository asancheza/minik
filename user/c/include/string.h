/* SPDX-License-Identifier: MIT */
#ifndef MINIK_STRING_H
#define MINIK_STRING_H
#include <stddef.h>
size_t strlen(const char *text);
int strcmp(const char *a, const char *b);
int memcmp(const void *a, const void *b, size_t size);
void *memcpy(void *restrict to, const void *restrict from, size_t size);
void *memmove(void *to, const void *from, size_t size);
void *memset(void *to, int byte, size_t size);
const char *strerror(int error);
#endif
