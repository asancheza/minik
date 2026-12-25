/* SPDX-License-Identifier: MIT */
#include <stdlib.h>
#include <string.h>
#include <strings.h>
#include <ctype.h>
size_t strnlen(const char *s, size_t n) {
    size_t i = 0; while (i < n && s[i]) ++i; return i;
}
int strncmp(const char *a, const char *b, size_t n) {
    while (n && *a && *a == *b) { ++a; ++b; --n; }
    return n ? (unsigned char)*a - (unsigned char)*b : 0;
}
char *strcpy(char *restrict d, const char *restrict s) {
    char *out = d; while ((*d++ = *s++)) {} return out;
}
char *strncpy(char *restrict d, const char *restrict s, size_t n) {
    size_t i = 0; for (; i < n && s[i]; ++i) d[i] = s[i];
    for (; i < n; ++i) d[i] = 0;
    return d;
}
char *strcat(char *restrict d, const char *restrict s) {
    strcpy(d + strlen(d), s); return d;
}
char *strncat(char *restrict d, const char *restrict s, size_t n) {
    size_t len = strlen(d), i = 0;
    while (i < n && s[i]) { d[len + i] = s[i]; ++i; }
    d[len + i] = 0; return d;
}
char *strchr(const char *s, int c) {
    do { if ((unsigned char)*s == (unsigned char)c) return (char *)s; } while (*s++);
    return NULL;
}
char *strrchr(const char *s, int c) {
    char *out = NULL;
    do { if ((unsigned char)*s == (unsigned char)c) out = (char *)s; } while (*s++);
    return out;
}
char *strstr(const char *s, const char *needle) {
    size_t n = strlen(needle);
    if (!n) return (char *)s;
    for (; *s; ++s) if (!strncmp(s, needle, n)) return (char *)s;
    return NULL;
}
size_t strspn(const char *s, const char *set) {
    size_t n = 0; while (s[n] && strchr(set, s[n])) ++n; return n;
}
size_t strcspn(const char *s, const char *set) {
    size_t n = 0; while (s[n] && !strchr(set, s[n])) ++n; return n;
}
char *strpbrk(const char *s, const char *set) {
    s += strcspn(s, set); return *s ? (char *)s : NULL;
}
char *strndup(const char *s, size_t n) {
    n = strnlen(s, n);
    char *out = malloc(n + 1);
    if (out) { memcpy(out, s, n); out[n] = 0; }
    return out;
}
char *strdup(const char *s) { return strndup(s, strlen(s)); }
void *memchr(const void *s, int c, size_t n) {
    const unsigned char *p = s;
    for (size_t i = 0; i < n; ++i)
        if (p[i] == (unsigned char)c) return (void *)(p + i);
    return NULL;
}
int strncasecmp(const char *a, const char *b, size_t n) {
    while (n) {
        int x = tolower((unsigned char)*a++), y = tolower((unsigned char)*b++);
        if (x != y || !x) return x - y;
        --n;
    }
    return 0;
}
int strcasecmp(const char *a, const char *b) { return strncasecmp(a, b, (size_t)-1); }
char *strcasestr(const char *s, const char *needle) {
    size_t n = strlen(needle);
    if (!n) return (char *)s;
    for (; *s; ++s) if (!strncasecmp(s, needle, n)) return (char *)s;
    return NULL;
}
