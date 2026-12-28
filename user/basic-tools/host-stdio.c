/* SPDX-License-Identifier: MIT */
/* Host-only: libc.c's puts glue, using the actual Minik FILE implementation. */
#include <stdio.h>
int puts(const char *text) {
    if (fputs(text, stdout) == EOF || fputc('\n', stdout) == EOF) return EOF;
    return 0;
}
