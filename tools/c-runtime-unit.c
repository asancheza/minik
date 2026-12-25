/* SPDX-License-Identifier: MIT */
#include <ctype.h>
#include <errno.h>
#include <fcntl.h>
#include <getopt.h>
#include <libgen.h>
#include <locale.h>
#include <minik.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <strings.h>
#include <time.h>
#include <unistd.h>
extern size_t test_page_count;
#define CHECK(x) do { if (!(x)) { fprintf(stderr, "unit:%d: %s\n", __LINE__, #x); return 1; } } while (0)
static int cmp(const void *a, const void *b) { return *(const int *)a - *(const int *)b; }
int main(void) {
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
    char buf[128], *end;
    CHECK(snprintf(buf, 5, "%s", "abcdef") == 6 && !strcmp(buf, "abcd"));
    CHECK(snprintf(NULL, 0, "%lld", (-9223372036854775807LL - 1)) == 20);
    CHECK(snprintf(buf, sizeof(buf), "%+08d|%#x|%.0d|%.*s", -12, 42u, 0, 3, "abcde") == 18);
    CHECK(!strcmp(buf, "-0000012|0x2a||abc"));
    CHECK(snprintf(buf, sizeof(buf), "%f", 1.0) == -1 && errno == ENOTSUP);
    CHECK(strtoll("-9223372036854775808!", &end, 10) == (-9223372036854775807LL - 1) && *end == '!');
    errno = 0;
    CHECK(strtoul("18446744073709551616x", &end, 10) == SIZE_MAX && errno == ERANGE && *end == 'x');
    const char *bad = "  +x"; CHECK(strtol(bad, &end, 10) == 0 && end == bad);
    CHECK(strtod("-12.5e2?", &end) == -1250.0 && *end == '?');
    CHECK(strtod("0x1.8p2!", &end) == 6.0 && *end == '!');
    CHECK(strtod("3e+", &end) == 3.0 && !strcmp(end, "e+"));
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
