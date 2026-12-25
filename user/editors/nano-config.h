/* SPDX-License-Identifier: GPL-3.0-or-later */
#ifndef MINIK_NANO_CONFIG_H
#define MINIK_NANO_CONFIG_H
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <stdarg.h>
#include <stdio.h>
#include <sys/types.h>
#include <strings.h>
#define MINIK_EDITOR 1
#define NANO_TINY 1
#define PACKAGE "nano"
#define PACKAGE_NAME "GNU nano"
#define PACKAGE_VERSION "9.4"
#define PACKAGE_STRING "GNU nano 9.4"
#define VERSION "9.4"
#define HAVE_LIMITS_H 1
#define HAVE_FSYNC 1
#define HAVE_GETOPT_LONG 1
#define HAVE_SNPRINTF 1
#define HAVE_STDINT_H 1
#define HAVE_STDBOOL_H 1
#define HAVE_STRCASECMP 1
#define HAVE_STRNCASECMP 1
#define HAVE_STRNLEN 1
#define HAVE_SYS_TIME_H 1
#define PATH_MAX 128
#define SYSCONFDIR "/etc"
#define LOCALEDIR "/share/locale"
#endif
