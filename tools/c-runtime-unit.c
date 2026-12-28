/* SPDX-License-Identifier: MIT */
#include <ctype.h>
#include <errno.h>
#include <fcntl.h>
#include <getopt.h>
#include <libgen.h>
#include <locale.h>
#include <math.h>
#include <minik.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <strings.h>
#include <time.h>
#include <unistd.h>
#include "../user/c/examples/pow-cases.h"
extern size_t test_page_count;
#define CHECK(x) do { if (!(x)) { fprintf(stderr, "unit:%d: %s\n", __LINE__, #x); return 1; } } while (0)
static int cmp(const void *a, const void *b) { return *(const int *)a - *(const int *)b; }
static int numerical_stream(void) {
    char text[128];
    FILE *f = fopen("build/c/host-numeric-stream", "w+"); CHECK(f);
    CHECK(fprintf(f, "%+010.2f/%.*e/%g\n", -1.25, 2, 1000.0, 0.125) == 26);
    CHECK(!fseek(f, 0, SEEK_SET));
    CHECK(fgets(text, sizeof text, f) == text &&
          !strcmp(text, "-000001.25/1.00e+03/0.125\n"));
    CHECK(!fclose(f));
    f = fopen("build/c/host-numeric-stream", "r"); CHECK(f);
    errno = 0;
    CHECK(fprintf(f, "%f", 1.25) == -1 && ferror(f) && errno == EBADF);
    CHECK(!fclose(f));
    CHECK(fprintf(NULL, "%f", 1.25) == -1 && errno == EINVAL);
    CHECK(printf("numerical stream: %.2f %.2e %.3g PASS\n", 1.25, 1000.0, 0.125) > 0);
    CHECK(!unlink("build/c/host-numeric-stream"));
    return 0;
}
int main(int argc, char **argv) {
    if (argc == 2 && !strcmp(argv[1], "--numerical-stream")) return numerical_stream();
    char *a = malloc(31), *b = malloc(80), *c = malloc(64);
    CHECK(a && b && c && !((uintptr_t)a & 15));
    memset(a, 'x', 31);
    free(b);
    CHECK(realloc(a, 100) == a && a[30] == 'x');
    free(c); free(a);
    size_t before = test_page_count;
    for (int i = 0; i < 10000; ++i) {
        char *p = calloc(64, 8); CHECK(p && !p[511]); free(p);
    }
    CHECK(test_page_count == before);
    CHECK(minik_heap_live_bytes() == 0);
    a = malloc(32); CHECK(a); a[0] = 17;
    CHECK(!realloc(a, SIZE_MAX) && errno == ENOMEM && a[0] == 17);
    CHECK(!calloc(SIZE_MAX, 2) && errno == ENOMEM);
    free(a);
    CHECK(minik_heap_live_bytes() == 0 && minik_heap_peak_bytes() >= 512);
    char *slots[64] = {0}; size_t lengths[64] = {0};
    unsigned seed = 7;
    for (int i = 0; i < 4000; ++i) {
        seed = seed * 1664525u + 1013904223u;
        size_t slot = seed % 64, size = (seed >> 8) % 7000 + 1;
        if (slots[slot]) {
            for (size_t n = 0; n < lengths[slot]; ++n)
                CHECK((unsigned char)slots[slot][n] == slot + 1);
        }
        if (seed & 128) {
            char *resized = realloc(slots[slot], size); CHECK(resized);
            size_t kept = lengths[slot] < size ? lengths[slot] : size;
            for (size_t n = 0; n < kept; ++n) CHECK((unsigned char)resized[n] == slot + 1);
            memset(resized, slot + 1, size); slots[slot] = resized; lengths[slot] = size;
        } else { free(slots[slot]); slots[slot] = NULL; lengths[slot] = 0; }
    }
    for (size_t i = 0; i < 64; ++i) free(slots[i]);
    CHECK(!minik_heap_live_bytes());
    char buf[128], *end;
    CHECK(snprintf(buf, 5, "%s", "abcdef") == 6 && !strcmp(buf, "abcd"));
    CHECK(snprintf(NULL, 0, "%lld", (-9223372036854775807LL - 1)) == 20);
    CHECK(snprintf(buf, sizeof(buf), "%+08d|%#x|%.0d|%.*s", -12, 42u, 0, 3, "abcde") == 18);
    CHECK(!strcmp(buf, "-0000012|0x2a||abc"));
    CHECK(snprintf(buf, sizeof(buf), "%f", 1.0) == 8 && !strcmp(buf, "1.000000"));
    CHECK(snprintf(buf, sizeof(buf), "%Lf", 1.0L) == -1 && errno == ENOTSUP);
    CHECK(strtoll("-9223372036854775808!", &end, 10) == (-9223372036854775807LL - 1) && *end == '!');
    errno = 0;
    CHECK(strtoul("18446744073709551616x", &end, 10) == SIZE_MAX && errno == ERANGE && *end == 'x');
    const char *bad = "  +x"; CHECK(strtol(bad, &end, 10) == 0 && end == bad);
    CHECK(strtod("-12.5e2?", &end) == -1250.0 && *end == '?');
    CHECK(strtod("0x1.8p2!", &end) == 6.0 && *end == '!');
    CHECK(strtod("3e+", &end) == 3.0 && !strcmp(end, "e+"));
#if defined(__x86_64__)
    int exponent;
    double whole;
    CHECK(floor(-1.25) == -2 && ceil(-1.25) == -1 && trunc(-1.25) == -1);
    CHECK(signbit(ceil(-0.25)) && round(-0.5) == -1);
    CHECK(frexp(0x1p-1074, &exponent) == 0.5 && exponent == -1073);
    CHECK(ldexp(0.5, -1073) == 0x1p-1074 && ldexp(0.5, 4) == 8);
    CHECK(sqrt(81) == 9 && pow(2, 10) == 1024 && pow(-2, 3) == -8);
    CHECK(pow(9, 0.5) == 3);
    for (size_t i = 0; i < sizeof(pow_cases) / sizeof(pow_cases[0]); ++i) {
        if (pow(pow_cases[i].x, pow_cases[i].y) != pow_cases[i].expected) {
            fprintf(stderr, "pow case %zu mismatch\n", i);
            return 1;
        }
    }
    CHECK(fmod(-7.5, 2) == -1.5 && fmod(0x1p900, 3) == 1);
    CHECK(modf(-1.25, &whole) == -0.25 && whole == -1);
    CHECK(signbit(modf(-INFINITY, &whole)) && whole == -INFINITY);
    CHECK(isinf(pow(-INFINITY, 0.5)) && !signbit(pow(-INFINITY, 0.5)));
    errno = 0; CHECK(isnan(sqrt(-1)) && errno == EDOM);
    errno = 0; CHECK(isinf(log(0)) && signbit(log(0)) && errno == ERANGE);
    errno = 0; CHECK(isnan(fmod(1, 0)) && errno == EDOM);
#endif
    int values[] = {3, -2, 8, 3, 0};
    qsort(values, 5, sizeof(int), cmp);
    CHECK(values[0] == -2 && values[4] == 8 && values[2] == 3);
    int key = 3; CHECK(bsearch(&key, values, 5, sizeof(int), cmp));
    CHECK(isspace('\t') && !isspace(0x85) && tolower('Q') == 'q' && isprint('~'));
    CHECK(!strcasecmp("HeLLo", "hello") && strcasestr("aBCde", "bcd"));
    CHECK(!strcmp(getenv("PATH"), "/bin") && !strcmp(getenv("EMPTY"), ""));
    CHECK(!setenv("PATH", "/data", 0) && !strcmp(getenv("PATH"), "/bin"));
    CHECK(!setenv("PATH", "/data", 1) && !strcmp(getenv("PATH"), "/data"));
    CHECK(!unsetenv("PATH") && !getenv("PATH"));
    CHECK(setenv("bad=name", "x", 1) == -1 && errno == EINVAL);
    CHECK(!strcmp(setlocale(LC_ALL, "C"), "C"));
    CHECK(!setlocale(LC_ALL, "en_US.UTF-8") && errno == ENOTSUP);
    CHECK(!strcmp(localeconv()->decimal_point, "."));
    unsigned char entropy[16];
    CHECK(!getentropy(entropy, sizeof(entropy)));
    CHECK(getentropy(entropy, 257) == -1 && errno == EIO);
    time_t clock = time(NULL);
    struct tm date;
    CHECK(clock == 1735689600 && gmtime_r(&clock, &date) == &date);
    CHECK(date.tm_year == 125 && date.tm_mon == 0 && date.tm_mday == 1 && date.tm_wday == 3);
    CHECK(!localtime_r(&clock, &date) && errno == ENOTSUP);
    char name[] = "/foo/bar///", dir[] = "/foo/bar///";
    CHECK(!strcmp(basename(name), "bar") && !strcmp(dirname(dir), "/foo"));
    char *args[] = {"tool", "-abvalue", "--alpha=17", "file", NULL};
    struct option options[] = {{"alpha", required_argument, NULL, 100}, {NULL, 0, NULL, 0}};
    optind = 0; opterr = 0;
    CHECK(getopt_long(4, args, "ab:", options, NULL) == 'a');
    CHECK(getopt_long(4, args, "ab:", options, NULL) == 'b' && !strcmp(optarg, "value"));
    CHECK(getopt_long(4, args, "ab:", options, NULL) == 100 && !strcmp(optarg, "17"));
    CHECK(getopt_long(4, args, "ab:", options, NULL) == -1 && optind == 3);
    FILE *f = fopen("build/c/host-stream", "w+"); CHECK(f);
    CHECK(fwrite("one\ntwo", 1, 7, f) == 7 && !fflush(f));
    CHECK(!fseek(f, 0, SEEK_SET));
    char *line = NULL; size_t cap = 0;
    CHECK(getline(&line, &cap, f) == 4 && !strcmp(line, "one\n"));
    CHECK(getline(&line, &cap, f) == 3 && !strcmp(line, "two") && feof(f));
    CHECK(getline(&line, &cap, f) == -1 && !ferror(f));
    CHECK(ungetc('Z', f) == 'Z' && !feof(f) && fgetc(f) == 'Z');
    CHECK(!fseek(f, 0, SEEK_SET));
    CHECK(fread(buf, 2, 4, f) == 3 && feof(f) && !memcmp(buf, "one\ntwo", 7));
    free(line); CHECK(!fclose(f));
    char absolute[129];
    CHECK(realpath("build/c/../c/host-stream", absolute) == absolute);
    CHECK(strstr(absolute, "/build/c/host-stream"));
    f = fdopen(-1, "r"); CHECK(!f && errno == EBADF);
    f = fopen("build/c/host-stream", "r"); CHECK(f);
    CHECK(fputc('x', f) == EOF && ferror(f) && errno == EBADF);
    clearerr(f); CHECK(!ferror(f));
    CHECK(setvbuf(f, NULL, _IOFBF, 0) == -1 && errno == ENOTSUP);
    CHECK(!fclose(f));
    /* Exhaustion must fail, preserve existing allocation and then permit reuse. */
    void *many[400]; size_t n = 0;
    while (n < 400 && (many[n] = malloc(4000))) ++n;
    CHECK(n < 400 && errno == ENOMEM && test_page_count <= 384);
    for (size_t i = 0; i < n; ++i) free(many[i]);
    a = malloc(4000); CHECK(a); free(a);
    return 0;
}
