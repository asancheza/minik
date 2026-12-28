/* SPDX-License-Identifier: MIT */
#include <ctype.h>
#include <errno.h>
#include <limits.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

int vsscanf(const char *restrict input, const char *restrict format, va_list args) {
    const char *start = input;
    int assigned = 0;
    if (!input || !format) { errno = EFAULT; return EOF; }
    while (*format) {
        if (isspace((unsigned char)*format)) {
            while (isspace((unsigned char)*format)) ++format;
            while (isspace((unsigned char)*input)) ++input;
            continue;
        }
        if (*format++ != '%') {
            if (!*input || *input != format[-1]) return assigned;
            ++input;
            continue;
        }
        if (*format == '%') {
            ++format;
            if (*input != '%') return assigned;
            ++input;
            continue;
        }
        int suppress = *format == '*', modifier = 0;
        if (suppress) ++format;
        unsigned width = 0;
        while (isdigit((unsigned char)*format)) {
            if (width > 100000) { errno = E2BIG; return EOF; }
            width = width * 10 + *format++ - '0';
        }
        if (*format == 'h') { ++format; modifier = -1; if (*format == 'h') { ++format; modifier = -2; } }
        else if (*format == 'l') { ++format; modifier = 1; if (*format == 'l') { ++format; modifier = 2; } }
        char conversion = *format++;
        if (!conversion) { errno = EINVAL; return EOF; }
        if (conversion == 'n') {
            if (modifier || width) { errno = ENOTSUP; return EOF; }
            if (!suppress) *va_arg(args, int *) = input - start;
            continue;
        }
        if (conversion != 'c') while (isspace((unsigned char)*input)) ++input;
        if (!*input) return assigned ? assigned : EOF;
        if (conversion == 's' || conversion == 'c') {
            if (modifier) { errno = ENOTSUP; return EOF; }
            size_t count = 0, limit = width ? width : conversion == 'c' ? 1 : UINT_MAX;
            while (input[count] && count < limit &&
                   (conversion == 'c' || !isspace((unsigned char)input[count]))) ++count;
            if (!count || (conversion == 'c' && count != limit)) return assigned;
            if (!suppress) {
                char *output = va_arg(args, char *);
                memcpy(output, input, count);
                if (conversion == 's') output[count] = 0;
                ++assigned;
            }
            input += count;
            continue;
        }
        if (!strchr("diuoxXfeg", conversion)) { errno = ENOTSUP; return EOF; }
        char field[512], *end;
        size_t count = strnlen(input, width && width < 511 ? width : 511);
        memcpy(field, input, count); field[count] = 0;
        int floating = strchr("feg", conversion) != NULL;
        unsigned long long unsigned_value = 0;
        long long signed_value = 0;
        double real_value = 0;
        int saved = errno;
        errno = 0;
        if (floating) real_value = strtod(field, &end);
        else if (conversion == 'd' || conversion == 'i')
            signed_value = strtoll(field, &end, conversion == 'i' ? 0 : 10);
        else unsigned_value = strtoull(field, &end, conversion == 'o' ? 8 :
                                       conversion == 'u' ? 10 : 16);
        if (end == field) { errno = saved; return assigned; }
        if (errno == ERANGE) return assigned;
        errno = saved;
        if (end - field == 511 && (!width || width > 511) && input[511]) {
            errno = E2BIG; return EOF;
        }
        if (!suppress) {
            if (floating) {
                if (modifier == 1) *va_arg(args, double *) = real_value;
                else if (!modifier) *va_arg(args, float *) = real_value;
                else { errno = ENOTSUP; return EOF; }
            } else if (conversion == 'd' || conversion == 'i') {
                long long minimum = modifier == -2 ? SCHAR_MIN : modifier == -1 ? SHRT_MIN :
                                    modifier == 0 ? INT_MIN : LLONG_MIN;
                long long maximum = modifier == -2 ? SCHAR_MAX : modifier == -1 ? SHRT_MAX :
                                    modifier == 0 ? INT_MAX : LLONG_MAX;
                if (signed_value < minimum || signed_value > maximum) { errno = ERANGE; return assigned; }
                if (modifier == -2) *va_arg(args, signed char *) = signed_value;
                else if (modifier == -1) *va_arg(args, short *) = signed_value;
                else if (!modifier) *va_arg(args, int *) = signed_value;
                else if (modifier == 1) *va_arg(args, long *) = signed_value;
                else *va_arg(args, long long *) = signed_value;
            } else {
                unsigned long long maximum = modifier == -2 ? UCHAR_MAX :
                    modifier == -1 ? USHRT_MAX : modifier == 0 ? UINT_MAX : ULLONG_MAX;
                if (unsigned_value > maximum) { errno = ERANGE; return assigned; }
                if (modifier == -2) *va_arg(args, unsigned char *) = unsigned_value;
                else if (modifier == -1) *va_arg(args, unsigned short *) = unsigned_value;
                else if (!modifier) *va_arg(args, unsigned *) = unsigned_value;
                else if (modifier == 1) *va_arg(args, unsigned long *) = unsigned_value;
                else *va_arg(args, unsigned long long *) = unsigned_value;
            }
            ++assigned;
        }
        input += end - field;
    }
    return assigned;
}
int sscanf(const char *restrict input, const char *restrict format, ...) {
    va_list args;
    va_start(args, format);
    int result = vsscanf(input, format, args);
    va_end(args);
    return result;
}
