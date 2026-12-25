/* SPDX-License-Identifier: MIT */
#ifndef MINIK_TIME_H
#define MINIK_TIME_H
#include <stddef.h>
typedef long time_t;
struct tm {
    int tm_sec, tm_min, tm_hour, tm_mday, tm_mon, tm_year;
    int tm_wday, tm_yday, tm_isdst;
};
time_t time(time_t *);
double difftime(time_t, time_t);
struct tm *gmtime_r(const time_t *, struct tm *);
struct tm *localtime_r(const time_t *, struct tm *);
struct tm *gmtime(const time_t *);
struct tm *localtime(const time_t *);
time_t mktime(struct tm *);
void tzset(void);
size_t strftime(char *restrict, size_t, const char *restrict, const struct tm *restrict);
#endif
