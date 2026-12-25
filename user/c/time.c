/* SPDX-License-Identifier: MIT */
#include <errno.h>
#include <stdint.h>
#include <sys/time.h>
#include <time.h>
#include <unistd.h>
extern long minik_c_syscall(unsigned long, unsigned long, unsigned long,
                           unsigned long, unsigned long);
time_t time(time_t *out) {
    long result = minik_c_syscall(64, 0, 0, 0, 0);
    if (out) *out = result;
    return result;
}
double difftime(time_t end, time_t start) { return (double)end - (double)start; }
int gettimeofday(struct timeval *restrict out, void *restrict zone) {
    if (!out) { errno = EFAULT; return -1; }
    /* CMOS only supplies whole UTC seconds, not microsecond resolution. */
    (void)zone;
    errno = ENOTSUP; return -1;
}
struct tm *gmtime_r(const time_t *clock, struct tm *out) {
    if (!clock || !out) { errno = EFAULT; return NULL; }
    if (*clock < 0) { errno = ERANGE; return NULL; }
    long days = *clock / 86400;
    long seconds = *clock % 86400;
    long year = 1970;
    if (days > 3652500) { errno = ERANGE; return NULL; }
    int weekday = (int)((days + 4) % 7);
    for (;;) {
        int leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        int length = leap ? 366 : 365;
        if (days < length) break;
        days -= length; ++year;
    }
    int yday = (int)days;
    int months[] = {31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31};
    if (year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)) months[1] = 29;
    int month = 0;
    while (days >= months[month]) days -= months[month++];
    *out = (struct tm){seconds % 60, seconds / 60 % 60, seconds / 3600,
                      days + 1, month, year - 1900, weekday, yday, 0};
    return out;
}
struct tm *localtime_r(const time_t *clock, struct tm *out) {
    (void)clock; (void)out; errno = ENOTSUP; return NULL;
}
static struct tm utc;
struct tm *gmtime(const time_t *clock) { return gmtime_r(clock, &utc); }
struct tm *localtime(const time_t *clock) { return localtime_r(clock, &utc); }
time_t mktime(struct tm *out) { (void)out; errno = ENOTSUP; return -1; }
void tzset(void) { errno = ENOTSUP; }
size_t strftime(char *restrict s, size_t n, const char *restrict fmt,
                 const struct tm *restrict date) {
    (void)s; (void)n; (void)fmt; (void)date;
    errno = ENOTSUP; return 0;
}
int getentropy(void *out, size_t n) {
    if (n > 256) { errno = EIO; return -1; }
    if (!n) return 0;
    if (!out) { errno = EFAULT; return -1; }
    long result = minik_c_syscall(65, (uintptr_t)out, n, 0, 0);
    if (result < 0) return -1;
    if ((size_t)result != n) { errno = EIO; return -1; }
    return 0;
}
