/* See LICENSE file for copyright and license details.
 * Minik adaptation: UTC whole seconds only; no clock setting or local zones. */
#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include "util.h"
#include "../native.h"

static void usage(void) {
    eprintf("usage: %s [-u] [-d epoch-seconds] [+format] (UTC only)\n", argv0);
}

int main(int argc, char *argv[]) {
    struct tm now;
    time_t t = time(NULL);
    char buf[BUFSIZ], *fmt = "%a %b %e %H:%M:%S %Z %Y";
    if (t == -1) eprintf("time:");
    ARGBEGIN {
    case 'd': t = estrtonum(EARGF(usage()), 0, LLONG_MAX); break;
    case 'u': break;
    default: usage();
    } ARGEND
    const char *zone = getenv("TZ");
    if (zone && *zone && strcmp(zone, "UTC") && strcmp(zone, "UTC0"))
        eprintf("TZ: only UTC is supported\n");
    if (argc) {
        if (argc != 1 || argv[0][0] != '+') usage();
        fmt = argv[0] + 1;
    }
    if (!gmtime_r(&t, &now)) eprintf("gmtime:");
    errno = 0;
    if (!basic_date_format(buf, sizeof(buf), fmt, &now, t) && errno)
        eprintf("format:");
    puts(buf);
    return fshut(stdout, "<stdout>");
}
