/* SPDX-License-Identifier: MIT */
#include <ctype.h>
#include <errno.h>
#include <limits.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

static int digit(int c) {
    if (isdigit(c)) return c - '0';
    if (isalpha(c)) return tolower(c) - 'a' + 10;
    return 99;
}
static unsigned long long integer(const char *s, char **end, int base,
                                  int *negative, int *overflow, unsigned long long limit) {
    const char *original = s;
    *overflow = 0; *negative = 0;
    if (end) *end = (char *)s;
    if (base && (base < 2 || base > 36)) { errno = EINVAL; return 0; }
    while (isspace((unsigned char)*s)) ++s;
    if (*s == '+' || *s == '-') { *negative = *s == '-'; ++s; }
    if ((base == 0 || base == 16) && s[0] == '0' &&
        (s[1] == 'x' || s[1] == 'X') && digit((unsigned char)s[2]) < 16) {
        base = 16; s += 2;
    }
    if (!base) base = *s == '0' ? 8 : 10;
    if (limit == LLONG_MAX && *negative) ++limit;
    const char *start = s;
    unsigned long long value = 0;
    int d;
    while ((d = digit((unsigned char)*s)) < base) {
        if (value > (limit - (unsigned)d) / (unsigned)base) *overflow = 1;
        else if (!*overflow) value = value * (unsigned)base + (unsigned)d;
        ++s;
    }
    if (end) *end = (char *)(s == start ? original : s);
    if (*overflow) { errno = ERANGE; value = limit; }
    return value;
}
long long strtoll(const char *s, char **end, int base) {
    int neg, overflow;
    unsigned long long v = integer(s, end, base, &neg, &overflow, LLONG_MAX);
    if (overflow) return neg ? LLONG_MIN : LLONG_MAX;
    return neg ? (long long)(0ULL - v) : (long long)v;
}
unsigned long long strtoull(const char *s, char **end, int base) {
    int neg, overflow;
    unsigned long long v = integer(s, end, base, &neg, &overflow, ULLONG_MAX);
    return neg && !overflow ? 0ULL - v : v;
}
long strtol(const char *s, char **end, int base) { return strtoll(s, end, base); }
unsigned long strtoul(const char *s, char **end, int base) { return strtoull(s, end, base); }
int atoi(const char *s) { return (int)strtol(s, NULL, 10); }
long atol(const char *s) { return strtol(s, NULL, 10); }
int abs(int n) { return n < 0 ? -n : n; }
long labs(long n) { return n < 0 ? -n : n; }

/* Decimal and hexadecimal input, bounded exponent work, C locale only.
 * Uses binary64 arithmetic; not a correctly-rounded decimal conversion. */
double strtod(const char *s, char **end) {
    const char *original = s;
    if (end) *end = (char *)s;
    while (isspace((unsigned char)*s)) ++s;
    int neg = 0;
    if (*s == '+' || *s == '-') { neg = *s == '-'; ++s; }
    if (tolower((unsigned char)s[0]) == 'i' && tolower((unsigned char)s[1]) == 'n' &&
        tolower((unsigned char)s[2]) == 'f') {
        s += 3;
        const char *tail = "inity";
        size_t n = 0;
        while (tail[n] && tolower((unsigned char)s[n]) == tail[n]) ++n;
        if (!tail[n]) s += n;
        if (end) *end = (char *)s;
        return neg ? -__builtin_inf() : __builtin_inf();
    }
    if (tolower((unsigned char)s[0]) == 'n' && tolower((unsigned char)s[1]) == 'a' &&
        tolower((unsigned char)s[2]) == 'n') {
        s += 3;
        if (*s == '(') {
            const char *p = s + 1;
            while (isalnum((unsigned char)*p) || *p == '_') ++p;
            if (*p == ')') s = p + 1;
        }
        if (end) *end = (char *)s;
        return neg ? -__builtin_nan("") : __builtin_nan("");
    }
    int base = 10, expbase = 10;
    if (s[0] == '0' && (s[1] == 'x' || s[1] == 'X') &&
        (digit((unsigned char)s[2]) < 16 ||
         (s[2] == '.' && digit((unsigned char)s[3]) < 16))) {
        base = 16; expbase = 2; s += 2;
    }
    int any = 0, fraction = 0, dot = 0, scale = 0, significant = 0;
    double value = 0;
    for (;;) {
        int d = digit((unsigned char)*s);
        if (d < base) {
            any = 1; ++s;
            if (significant < 18) {
                value = value * base + d;
                if (value != 0) ++significant;
                if (dot) ++fraction;
            } else if (!dot && scale < 100000) ++scale;
        } else if (*s == '.' && !dot) { dot = 1; ++s; }
        else break;
    }
    if (!any) { if (end) *end = (char *)original; return 0; }
    int exponent = 0, eneg = 0;
    if ((base == 10 && (*s == 'e' || *s == 'E')) ||
        (base == 16 && (*s == 'p' || *s == 'P'))) {
        const char *p = s + 1;
        if (*p == '+' || *p == '-') { eneg = *p == '-'; ++p; }
        if (isdigit((unsigned char)*p)) {
            do { if (exponent < 100000) exponent = exponent * 10 + *p - '0'; ++p; }
            while (isdigit((unsigned char)*p));
            s = p;
        }
    }
    exponent = (eneg ? -exponent : exponent) + (scale - fraction) * (base == 16 ? 4 : 1);
    if (end) *end = (char *)s;
    if (value) {
        if (exponent > 4096) { errno = ERANGE; value = __builtin_inf(); }
        else if (exponent < -4096) { errno = ERANGE; value = 0; }
        else {
            while (exponent > 0) { value *= expbase; --exponent; }
            while (exponent < 0) { value /= expbase; ++exponent; }
            if (!__builtin_isfinite(value) || value < __DBL_MIN__) errno = ERANGE;
        }
    }
    return neg ? -value : value;
}
double atof(const char *s) { return strtod(s, NULL); }

static void swap(unsigned char *a, unsigned char *b, size_t size) {
    while (size--) { unsigned char c = *a; *a++ = *b; *b++ = c; }
}
static void sift(unsigned char *base, size_t root, size_t count, size_t size,
                 int (*cmp)(const void *, const void *)) {
    while (root < count / 2) {
        size_t child = root * 2 + 1;
        if (child + 1 < count && cmp(base + child * size, base + (child + 1) * size) < 0) ++child;
        if (cmp(base + root * size, base + child * size) >= 0) return;
        swap(base + root * size, base + child * size, size);
        root = child;
    }
}
void qsort(void *ptr, size_t count, size_t size, int (*cmp)(const void *, const void *)) {
    if (!size || count < 2) return;
    unsigned char *base = ptr;
    for (size_t root = count / 2; root;) sift(base, --root, count, size, cmp);
    for (size_t n = count; n > 1;) {
        swap(base, base + --n * size, size);
        sift(base, 0, n, size, cmp);
    }
}
void *bsearch(const void *key, const void *ptr, size_t count, size_t size,
               int (*cmp)(const void *, const void *)) {
    const unsigned char *base = ptr;
    while (count) {
        size_t mid = count / 2;
        const void *p = base + mid * size;
        int c = cmp(key, p);
        if (!c) return (void *)p;
        if (c < 0) count = mid;
        else { base += (mid + 1) * size; count -= mid + 1; }
    }
    return NULL;
}
