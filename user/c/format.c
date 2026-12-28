/* SPDX-License-Identifier: MIT */
#include <errno.h>
#include <float.h>
#include <limits.h>
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

typedef struct {
    char *buffer;
    size_t cap, count;
    FILE *file;
    int failed;
} output;
static void emit(output *o, char c) {
    if (o->failed) return;
    if (o->count == (size_t)__INT_MAX__) { errno = EOVERFLOW; o->failed = 1; return; }
    if (o->file && fputc((unsigned char)c, o->file) == EOF) { o->failed = 1; return; }
    if (o->buffer && o->count + 1 < o->cap) o->buffer[o->count] = c;
    ++o->count;
}
static void repeat(output *o, char c, int n) { while (n-- > 0 && !o->failed) emit(o, c); }
#include "format-fp.inc"
static int number(const char **fmt, int *out) {
    int n = 0;
    while (**fmt >= '0' && **fmt <= '9') {
        int d = *(*fmt)++ - '0';
        if (n > (__INT_MAX__ - d) / 10) { errno = EOVERFLOW; return -1; }
        n = n * 10 + d;
    }
    *out = n; return 0;
}
static int format(output *o, const char *fmt, va_list args) {
    while (*fmt && !o->failed) {
        if (*fmt != '%') { emit(o, *fmt++); continue; }
        ++fmt;
        int left = 0, zero = 0, plus = 0, space = 0, alt = 0;
        for (;;) {
            if (*fmt == '-') left = 1;
            else if (*fmt == '0') zero = 1;
            else if (*fmt == '+') plus = 1;
            else if (*fmt == ' ') space = 1;
            else if (*fmt == '#') alt = 1;
            else break;
            ++fmt;
        }
        int width = 0, precision = -1;
        if (*fmt == '*') {
            width = va_arg(args, int); ++fmt;
            if (width < 0) {
                if (width == -__INT_MAX__ - 1) { errno = EOVERFLOW; o->failed = 1; break; }
                left = 1; width = -width;
            }
        } else if (number(&fmt, &width) < 0) { o->failed = 1; break; }
        if (*fmt == '.') {
            ++fmt; precision = 0;
            if (*fmt == '*') { precision = va_arg(args, int); ++fmt; }
            else if (number(&fmt, &precision) < 0) { o->failed = 1; break; }
        }
        enum { NORMAL, HH, H, L, LL, Z, T, J, BIGL } length = NORMAL;
        if (*fmt == 'h') { ++fmt; length = H; if (*fmt == 'h') { ++fmt; length = HH; } }
        else if (*fmt == 'l') { ++fmt; length = L; if (*fmt == 'l') { ++fmt; length = LL; } }
        else if (*fmt == 'z') { ++fmt; length = Z; }
        else if (*fmt == 't') { ++fmt; length = T; }
        else if (*fmt == 'j') { ++fmt; length = J; }
        else if (*fmt == 'L') { ++fmt; length = BIGL; }
        char spec = *fmt;
        if (spec) ++fmt;
        if (length == BIGL) { errno = ENOTSUP; o->failed = 1; break; }
        if (spec == 'e' || spec == 'E' || spec == 'f' || spec == 'F' ||
            spec == 'g' || spec == 'G') {
            if (length != NORMAL && length != L) {
                errno = ENOTSUP; o->failed = 1; break;
            }
            int flags = (left ? LEFT_ADJ : 0) | (zero && !left ? ZERO_PAD : 0) |
                (plus ? MARK_POS : 0) | (space ? PAD_POS : 0) | (alt ? ALT_FORM : 0);
            if (fmt_fp(o, va_arg(args, double), width, precision, flags, spec) < 0) {
                errno = EOVERFLOW; o->failed = 1;
            }
            continue;
        }
        if (spec == 's' || spec == 'c' || spec == '%') {
            char c = spec == '%' ? '%' : spec == 'c' ? (char)va_arg(args, int) : 0;
            const char *s = spec == 's' ? va_arg(args, const char *) : &c;
            if (!s) s = "(null)";
            size_t n = spec == 's' ? (precision < 0 ? strlen(s) : strnlen(s, precision)) : 1;
            if (!left && width > (int)n) repeat(o, ' ', width - (int)n);
            for (size_t i = 0; i < n; ++i) emit(o, s[i]);
            if (left && width > (int)n) repeat(o, ' ', width - (int)n);
            continue;
        }
        if (spec != 'd' && spec != 'i' && spec != 'u' && spec != 'o' &&
            spec != 'x' && spec != 'X' && spec != 'p') {
            /* %n and unsupported conversions fail explicitly. */
            errno = ENOTSUP; o->failed = 1; break;
        }
        unsigned long long value;
        char sign = 0;
        if (spec == 'd' || spec == 'i') {
            long long v = length == LL || length == J ? va_arg(args, long long) :
                length == L || length == Z || length == T ? va_arg(args, long) : va_arg(args, int);
            if (length == HH) v = (signed char)v;
            if (length == H) v = (short)v;
            if (v < 0) { sign = '-'; value = 0ULL - (unsigned long long)v; }
            else { value = (unsigned long long)v; sign = plus ? '+' : space ? ' ' : 0; }
        } else if (spec == 'p') { value = (uintptr_t)va_arg(args, void *); alt = 1; }
        else {
            value = length == LL || length == J ? va_arg(args, unsigned long long) :
                length == L || length == Z || length == T ? va_arg(args, unsigned long) :
                va_arg(args, unsigned int);
            if (length == HH) value = (unsigned char)value;
            if (length == H) value = (unsigned short)value;
        }
        unsigned base = spec == 'o' ? 8 : spec == 'x' || spec == 'X' || spec == 'p' ? 16 : 10;
        const char *digits = spec == 'X' ? "0123456789ABCDEF" : "0123456789abcdef";
        char reversed[64], prefix[3];
        int n = 0, p = 0;
        unsigned long long original = value;
        if (value || precision != 0) do { reversed[n++] = digits[value % base]; value /= base; } while (value);
        if (sign) prefix[p++] = sign;
        if (alt && base == 16 && (original || spec == 'p')) {
            prefix[p++] = '0'; prefix[p++] = spec == 'X' ? 'X' : 'x';
        }
        if (alt && base == 8 && (!n || reversed[n - 1] != '0') && precision <= n)
            precision = n + 1;
        int zeros = precision > n ? precision - n : 0;
        int pad = width > n + zeros + p ? width - n - zeros - p : 0;
        if (!left && (!zero || precision >= 0)) repeat(o, ' ', pad);
        for (int i = 0; i < p; ++i) emit(o, prefix[i]);
        if (!left && zero && precision < 0) repeat(o, '0', pad);
        repeat(o, '0', zeros);
        while (n) emit(o, reversed[--n]);
        if (left) repeat(o, ' ', pad);
    }
    if (o->buffer && o->cap) o->buffer[o->count < o->cap ? o->count : o->cap - 1] = 0;
    return o->failed ? -1 : (int)o->count;
}
int vsnprintf(char *restrict s, size_t n, const char *restrict fmt, va_list ap) {
    if ((!s && n) || !fmt) { errno = EINVAL; return -1; }
    output o = {s, n, 0, NULL, 0};
    va_list copy; va_copy(copy, ap);
    int result = format(&o, fmt, copy); va_end(copy); return result;
}
int snprintf(char *restrict s, size_t n, const char *restrict fmt, ...) {
    va_list ap; va_start(ap, fmt); int r = vsnprintf(s, n, fmt, ap); va_end(ap); return r;
}
int vsprintf(char *restrict s, const char *restrict fmt, va_list ap) {
    return vsnprintf(s, SIZE_MAX, fmt, ap);
}
int sprintf(char *restrict s, const char *restrict fmt, ...) {
    va_list ap; va_start(ap, fmt); int r = vsprintf(s, fmt, ap); va_end(ap); return r;
}
int vfprintf(FILE *restrict f, const char *restrict fmt, va_list ap) {
    if (!f || !fmt) { errno = EINVAL; return -1; }
    output o = {NULL, 0, 0, f, 0};
    va_list copy; va_copy(copy, ap);
    int result = format(&o, fmt, copy); va_end(copy); return result;
}
int fprintf(FILE *restrict f, const char *restrict fmt, ...) {
    va_list ap; va_start(ap, fmt); int r = vfprintf(f, fmt, ap); va_end(ap); return r;
}
int vprintf(const char *restrict fmt, va_list ap) { return vfprintf(stdout, fmt, ap); }
int printf(const char *restrict fmt, ...) {
    va_list ap; va_start(ap, fmt); int r = vprintf(fmt, ap); va_end(ap); return r;
}
