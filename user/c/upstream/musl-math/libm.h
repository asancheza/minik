/* SPDX-License-Identifier: MIT
 * Selected musl binary64 support definitions; see COPYRIGHT and MINIK.md.
 */
#ifndef MINIK_POW_LIBM_H
#define MINIK_POW_LIBM_H
#include <stdint.h>
#include <math.h>
#include "features.h"
_Static_assert(__FLT_EVAL_METHOD__ == 0, "pow requires binary64 evaluation");
#define WANT_ROUNDING 1
#define WANT_SNAN 0
#define issignaling_inline(x) 0
#define TOINT_INTRINSICS 0
#define predict_false(x) __builtin_expect(!!(x), 0)
#define asuint64(f) ((union { double value; uint64_t bits; }){.value = (f)}).bits
#define asdouble(i) ((union { uint64_t bits; double value; }){.bits = (i)}).value
static inline double eval_as_double(double x) { double y = x; return y; }
static inline double fp_barrier(double x) { volatile double y = x; return y; }
static inline void fp_force_eval(double x) { volatile double y; y = x; (void)y; }
hidden double __math_xflow(uint32_t, double);
hidden double __math_oflow(uint32_t);
hidden double __math_uflow(uint32_t);
hidden double __math_invalid(double);
#endif
