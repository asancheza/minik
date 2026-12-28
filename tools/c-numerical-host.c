/* SPDX-License-Identifier: MIT */
#include <errno.h>
#include <float.h>
#include <limits.h>
#include <math.h>
#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

extern int test_snprintf(char *, size_t, const char *, ...);
extern int test_vsnprintf(char *, size_t, const char *, va_list);
extern int test_sprintf(char *, const char *, ...);
extern double test_sin(double), test_cos(double), test_atan(double);
extern double test_atan2(double, double);
extern int test_errno;

static int variadic(char *s, size_t n, const char *fmt, ...) {
    va_list ap;
    va_start(ap, fmt);
    int result = test_vsnprintf(s, n, fmt, ap);
    va_end(ap);
    return result;
}
static int compare(const char *fmt, double x, int width, int precision) {
    char expected[4096], actual[4096];
    int count = snprintf(expected, sizeof expected, fmt, width, precision, x);
    size_t caps[] = {0, 1, 2, 8, 40, sizeof actual};
    for (size_t i = 0; i < sizeof caps / sizeof caps[0]; ++i) {
        memset(actual, 0xa5, sizeof actual);
        int result = variadic(caps[i] ? actual : NULL, caps[i], fmt, width, precision, x);
        size_t copied = caps[i] ? ((size_t)count < caps[i] ? (size_t)count : caps[i] - 1) : 0;
        if (result != count || (caps[i] && (memcmp(actual, expected, copied) || actual[copied]))) {
            fprintf(stderr, "format %s x=%a width=%d precision=%d cap=%zu: got %d '%.*s', expected %d '%s'\n",
                    fmt, x, width, precision, caps[i], result, (int)copied, actual, count, expected);
            return 1;
        }
        if (caps[i] < sizeof actual && (unsigned char)actual[caps[i]] != 0xa5) return 1;
    }
    return 0;
}
static uint64_t bits(double x) {
    union { double d; uint64_t u; } value = {.d = x};
    return value.u;
}
static int close_result(double actual, double expected) {
    if (isnan(expected)) return isnan(actual);
    if (actual == expected) return expected != 0 || signbit(actual) == signbit(expected);
    if (!isfinite(expected) || !isfinite(actual) || signbit(actual) != signbit(expected)) return 0;
    uint64_t a = bits(actual), b = bits(expected);
    return (a > b ? a - b : b - a) <= 2;
}
int main(void) {
    const double values[] = {0, -0.0, 0.5, -0.5, 1.25, 1.75, 2.5, 3.5, 9.9995,
        999999.5, 0.0000999995, 0.00000999995, 0.1, -12.75, DBL_MAX, DBL_MIN,
        0x1p-1074, -0x1p-1074, 0x1.fffffffffffffp-1023, INFINITY, -INFINITY, NAN, -NAN};
    const char *formats[] = {"%*.*e", "%*.*E", "%*.*f", "%*.*F", "%*.*g", "%*.*G",
        "%+0*.*f", "%#*.*g", "%-#*.*G", "% *.*e", "%+*.*F", "%0*.*g"};
    const int precisions[] = {-3, 0, 1, 2, 6, 17, 40, 1100};
    unsigned comparisons = 0;
    for (size_t i = 0; i < sizeof values / sizeof values[0]; ++i)
        for (size_t f = 0; f < sizeof formats / sizeof formats[0]; ++f)
            for (size_t p = 0; p < sizeof precisions / sizeof precisions[0]; ++p) {
                /* glibc loses #g trailing zeros on exponent-carry rounding.
                 * Check that case against the specified six significant digits below. */
                if ((f == 7 || f == 8) && i >= 8 && i <= 11) continue;
                int width = p & 1 ? -28 : 28;
                if (compare(formats[f], values[i], width, precisions[p])) return 1;
                ++comparisons;
            }
    char text[128];
    if (test_snprintf(text, sizeof text, "%#g", 999999.5) != 11 ||
        strcmp(text, "1.00000e+06")) return 2;
    if (test_sprintf(text, "%d/%.2f/%s/%g/%lld", 7, 1.25, "ok", 1000.0, 1234567890123LL) != 28 ||
        strcmp(text, "7/1.25/ok/1000/1234567890123")) return 2;
    if (test_snprintf(text, sizeof text, "%Lf", 1.0L) != -1 || test_errno != 95) return 3;
    int written = 42;
    if (test_snprintf(text, sizeof text, "%n", &written) != -1 || written != 42 || test_errno != 95) return 3;
    if (test_snprintf(text, sizeof text, "%.*f", INT_MAX, 1.0) != -1 || test_errno != 75) return 4;
    if (test_snprintf(text, sizeof text, "%*f", INT_MIN, 1.0) != -1 || test_errno != 75) return 4;
    if (test_snprintf(NULL, 1, "%f", 1.0) != -1 || test_errno != 22) return 4;
    const double inputs[] = {0, -0.0, 0x1p-1074, -0x1p-1074, 0x1p-27, -0x1p-27,
        0.5, -0.5, 0x1.921fb54442d18p0, 0x1.921fb54442d17p0, 0x1.921fb54442d19p0,
        0x1.921fb54442d18p1, -0x1.921fb54442d18p1, 1e10, -1e10,
        1e100, -1e100, 0x1p900, -0x1p900, DBL_MAX, -DBL_MAX, INFINITY, -INFINITY, NAN};
    double (*mine[])(double) = {test_sin, test_cos, test_atan};
    double (*host[])(double) = {sin, cos, atan};
    for (size_t i = 0; i < sizeof inputs / sizeof inputs[0]; ++i)
        for (size_t f = 0; f < 3; ++f) {
            double a = mine[f](inputs[i]), b = host[f](inputs[i]);
            if (!close_result(a, b)) {
                fprintf(stderr, "trig %zu x=%a: got %a expected %a\n", f, inputs[i], a, b);
                return 5;
            }
        }
    for (size_t i = 0; i < sizeof inputs / sizeof inputs[0]; ++i)
        for (size_t j = 0; j < sizeof inputs / sizeof inputs[0]; ++j)
            if (!close_result(test_atan2(inputs[i], inputs[j]), atan2(inputs[i], inputs[j]))) return 6;
    printf("numerical host: %u format fixtures x 6 capacities; trig edges/large arguments within 2 ULP PASS\n",
           comparisons);
    return 0;
}
