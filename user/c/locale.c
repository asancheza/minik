/* SPDX-License-Identifier: MIT */
#include <errno.h>
#include <limits.h>
#include <locale.h>
#include <stdlib.h>
#include <string.h>
char *setlocale(int category, const char *name) {
    static char c_locale[] = "C";
    if (category < LC_ALL || category > LC_TIME) { errno = EINVAL; return NULL; }
    if (!name) return c_locale;
    if (!*name) {
        name = getenv("LC_ALL");
        if (!name || !*name) name = getenv("LANG");
        if (!name || !*name) name = "C";
    }
    if (strcmp(name, "C") && strcmp(name, "POSIX")) { errno = ENOTSUP; return NULL; }
    return c_locale;
}
struct lconv *localeconv(void) {
    static char dot[] = ".", empty[] = "";
    static struct lconv c = {
        dot, empty, empty, empty, empty, empty, empty, empty, empty, empty,
        CHAR_MAX, CHAR_MAX, CHAR_MAX, CHAR_MAX, CHAR_MAX, CHAR_MAX, CHAR_MAX, CHAR_MAX,
        CHAR_MAX, CHAR_MAX, CHAR_MAX, CHAR_MAX, CHAR_MAX, CHAR_MAX
    };
    return &c;
}
