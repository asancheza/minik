/* SPDX-License-Identifier: MIT */
#ifndef MINIK_MATH_H
#define MINIK_MATH_H
#define HUGE_VAL (__builtin_inf())
#define INFINITY (__builtin_inff())
#define NAN (__builtin_nanf(""))
#define isnan(x) __builtin_isnan(x)
#define isinf(x) __builtin_isinf(x)
#define isfinite(x) __builtin_isfinite(x)
#define isnormal(x) __builtin_isnormal(x)
#define signbit(x) __builtin_signbit(x)
typedef float float_t;
typedef double double_t;
double fabs(double);
double copysign(double, double);
double floor(double);
double ceil(double);
double trunc(double);
double round(double);
double frexp(double, int *);
double ldexp(double, int);
double scalbn(double, int);
double fmod(double, double);
double modf(double, double *);
double sqrt(double);
double pow(double, double);
double log(double);
double log2(double);
double log10(double);
double exp(double);
double exp2(double);
double sin(double);
double cos(double);
double atan(double);
double atan2(double, double);
#endif
