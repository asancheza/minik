/* SPDX-License-Identifier: MIT */
#ifndef MINIK_STDIO_H
#define MINIK_STDIO_H
/* No FILE streams, buffering, printf or host libc. */
int puts(const char *text);
void perror(const char *label);
int rename(const char *oldpath, const char *newpath);
#endif
