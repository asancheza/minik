/* SPDX-License-Identifier: MIT */
#ifndef MINIK_ASSERT_H
#define MINIK_ASSERT_H
#include <stdio.h>
#include <stdlib.h>
#ifdef NDEBUG
#define assert(x) ((void)0)
#else
#define assert(x) ((x) ? (void)0 : \
    (void)(fprintf(stderr, "%s:%d: assertion failed: %s\n", __FILE__, __LINE__, #x), abort()))
#endif
#define static_assert _Static_assert
#endif
