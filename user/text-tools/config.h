/* SPDX-License-Identifier: MIT */
#ifndef MINIK_MAWK_CONFIG_H
#define MINIK_MAWK_CONFIG_H
#define HAVE_CONFIG_H 1
#define HAVE_ERRNO_H 1
#define HAVE_ENVIRON 1
#define HAVE_FCNTL_H 1
#define HAVE_FSTAT 1
#define HAVE_INTTYPES_H 1
#define HAVE_LIMITS_H 1
#define HAVE_LONG_LONG 1
#define HAVE_INT64_T 1
#define HAVE_UINT64_T 1
#define HAVE_ISINF 1
#define HAVE_ISNAN 1
#define HAVE_STDINT_H 1
#define HAVE_STDLIB_H 1
#define HAVE_STRINGS_H 1
#define HAVE_STRING_H 1
#define HAVE_SYS_STAT_H 1
#define HAVE_SYS_TYPES_H 1
#define HAVE_UNISTD_H 1
#define LOCAL_REGEXP 1
#define SIZEOF_DOUBLE 8
#define SIZEOF_FLOAT 4
#define SIZEOF_INT64_T 8
#define SIZEOF_LONG 8
#define SIZEOF_LONG_LONG 8
#define SIZE_T_STDDEF_H 1
#define STDC_HEADERS 1
#define SYSTEM_NAME "Minik"
#define GCC_NORETURN __attribute__((noreturn))
#define GCC_UNUSED __attribute__((unused))
#define GCC_PRINTFLIKE(fmt, arg) __attribute__((format(printf, fmt, arg)))
#define GCC_SCANFLIKE(fmt, arg) __attribute__((format(scanf, fmt, arg)))
#define OPT_TRACE 0
#endif
