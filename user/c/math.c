/* SPDX-License-Identifier: MIT */
#include <errno.h>
#include <math.h>
#include <stdint.h>
typedef union { double f; uint64_t u; } binary64;
double fabs(double x) { binary64 b = {.f = x}; b.u &= UINT64_C(0x7fffffffffffffff); return b.f; }
double copysign(double x, double y) {
    binary64 a = {.f = x}, b = {.f = y};
    a.u = (a.u & UINT64_C(0x7fffffffffffffff)) | (b.u & UINT64_C(0x8000000000000000));
    return a.f;
}
double trunc(double x) {
    binary64 b = {.f = x};
    int exponent = (int)(b.u >> 52 & 2047) - 1023;
    if (exponent >= 52) return x;
    if (exponent < 0) return copysign(0, x);
    b.u &= ~((UINT64_C(1) << (52 - exponent)) - 1);
    return b.f;
}
double floor(double x) { double t = trunc(x); return x < t ? t - 1 : t; }
double ceil(double x) { double t = trunc(x); return x > t ? t + 1 : t; }
double round(double x) {
    double t = trunc(x);
    if (fabs(x - t) >= 0.5) t += copysign(1, x);
    return t;
}
double modf(double x, double *whole) {
    *whole = trunc(x);
    return isinf(x) ? copysign(0, x) : copysign(x - *whole, x);
}
double frexp(double x, int *exponent) {
    binary64 b = {.f = x};
    int e = (int)(b.u >> 52 & 2047);
    *exponent = 0;
    if (!x || e == 2047) return x;
    if (!e) { x *= 0x1p54; b.f = x; e = (int)(b.u >> 52 & 2047); *exponent = -54; }
    *exponent += e - 1022;
    b.u = (b.u & UINT64_C(0x800fffffffffffff)) | UINT64_C(0x3fe0000000000000);
    return b.f;
}
double ldexp(double x, int exponent) {
    if (!x || !isfinite(x)) return x;
    if (exponent > 4096) { errno = ERANGE; return copysign(HUGE_VAL, x); }
    if (exponent < -4096) { errno = ERANGE; return copysign(0, x); }
    while (exponent > 1023) { x *= 0x1p1023; exponent -= 1023; }
    while (exponent < -1022) { x *= 0x1p-1022; exponent += 1022; }
    binary64 scale = {.u = (uint64_t)(exponent + 1023) << 52};
    x *= scale.f;
    if (!isfinite(x) || fabs(x) < 0x1p-1022) errno = ERANGE;
    return x;
}
double scalbn(double x, int exponent) { return ldexp(x, exponent); }
double sqrt(double x) {
    if (x < 0) { errno = EDOM; return NAN; }
    double out;
    __asm__ volatile("sqrtsd %1, %0" : "=x"(out) : "x"(x));
    return out;
}
double fmod(double x, double y) {
    if (!y || isinf(x)) { errno = EDOM; return NAN; }
    if (isnan(x) || isnan(y)) return x + y;
    if (isinf(y)) return x;
    double result;
    unsigned short status;
    __asm__ volatile("fldl %3; fldl %2; 1: fprem; fnstsw %%ax; test $0x400, %%ax; jnz 1b; "
                     "fstpl %0; fstp %%st(0)"
                     : "=m"(result), "=&a"(status) : "m"(x), "m"(y) : "cc", "st", "st(1)");
    return result;
}
static double logarithm(double x, double multiplier) {
    if (x < 0) { errno = EDOM; return NAN; }
    if (!x) { errno = ERANGE; return -HUGE_VAL; }
    double out;
    __asm__ volatile("fldl %1; fldl %2; fyl2x; fstpl %0"
                     : "=m"(out) : "m"(multiplier), "m"(x) : "st", "st(1)");
    return out;
}
double log2(double x) { return logarithm(x, 1.0); }
double log(double x) { return logarithm(x, 0x1.62e42fefa39efp-1); }
double log10(double x) { return logarithm(x, 0x1.34413509f79ffp-2); }
double exp2(double x) {
    if (isnan(x)) return x;
    if (x >= 1024) { errno = ERANGE; return HUGE_VAL; }
    if (x < -1075) { errno = ERANGE; return 0; }
    double whole = floor(x), part = x - whole, out;
    __asm__ volatile("fldl %1; f2xm1; fld1; faddp; fstpl %0"
                     : "=m"(out) : "m"(part) : "st", "st(1)");
    return ldexp(out, (int)whole);
}
double exp(double x) { return exp2(x * 0x1.71547652b82fep+0); }
double pow(double x, double y) {
    if (!y || x == 1) return 1;
    if (isnan(x) || isnan(y)) return x + y;
    if (isinf(y)) {
        double a = fabs(x);
        if (a == 1) return 1;
        return (a > 1) == (y > 0) ? HUGE_VAL : 0;
    }
    int negative = signbit(x) && trunc(y) == y && fmod(fabs(y), 2) == 1;
    if (isinf(x)) {
        double out = y > 0 ? HUGE_VAL : 0;
        return copysign(out, negative ? -1 : 1);
    }
    if (!x) {
        if (y < 0) errno = ERANGE;
        return copysign(y < 0 ? HUGE_VAL : 0, negative ? -1 : 1);
    }
    if (x < 0 && trunc(y) != y) { errno = EDOM; return NAN; }
    double out = exp2(y * log2(fabs(x)));
    return negative ? -out : out;
}
