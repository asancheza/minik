/* SPDX-License-Identifier: MIT */
#include <errno.h>
#include <fcntl.h>
#include <math.h>
#include <minik.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>
#include "pow-cases.h"
#define CHECK(x) do { if (!(x)) { fprintf(stderr, "foundation:%d: %s: %s\n", \
    __LINE__, #x, strerror(errno)); return 1; } } while (0)
static void exit_first(void) { puts("C exit: first"); }
static void exit_second(void) { puts("C exit: second"); }
int main(int argc, char **argv) {
    CHECK(argc >= 2 && !argv[argc]);
    if (!strcmp(argv[1], "args")) {
        CHECK(argc == 4 && !strcmp(argv[2], "a b") && !strcmp(argv[3], ""));
        puts("C foundation: vector args OK"); return 0;
    }
    if (!strcmp(argv[1], "ro")) {
        int fd = open("/data/resize", O_RDONLY); CHECK(fd >= 0);
        CHECK(ftruncate(fd, 1) < 0 && errno == EBADF);
        CHECK(fsync(fd) == 0 && close(fd) == 0);
        CHECK(open("/data/resize", O_RDWR) < 0 && errno == EROFS);
        puts("C foundation: readonly OK"); return 0;
    }
    if (!strcmp(argv[1], "exclusive")) {
        char bytes[9];
        int fd = open("/data/exclusive", O_RDWR | O_CREAT | O_EXCL, 0644u);
        CHECK(fd >= 0);
        CHECK(write(fd, "protected", 9) == 9 && !fsync(fd) && !close(fd));
        CHECK(open("/data/exclusive", O_WRONLY | O_CREAT | O_EXCL | O_TRUNC,
                   0644u) < 0 && errno == EEXIST);
        CHECK(open("/data/exclusive", O_WRONLY | O_EXCL) < 0 && errno == EINVAL);
        fd = open("/data/exclusive", O_RDONLY); CHECK(fd >= 0);
        CHECK(read(fd, bytes, sizeof(bytes)) == sizeof(bytes) &&
              !memcmp(bytes, "protected", sizeof(bytes)) && !close(fd));
        CHECK(!unlink("/data/exclusive"));
        puts("C foundation: exclusive OK"); return 0;
    }
    CHECK(!strcmp(argv[1], "test"));
    CHECK(atexit(exit_first) == 0 && atexit(exit_second) == 0);
    pid_t pid = getpid(); CHECK(pid > 0 && getpid() == pid);
    unsigned char entropy[16]; CHECK(getentropy(entropy, sizeof(entropy)) == 0);
    char *p = malloc(48), *next = malloc(96);
    CHECK(p && next && !((uintptr_t)p & 15));
    memset(p, 0x5a, 48); free(next);
    CHECK(realloc(p, 128) == p && p[47] == 0x5a);
    free(p);
    size_t before = minik_heap_pages();
    for (int i = 0; i < 10000; ++i) {
        p = calloc(64, 8); CHECK(p && !p[511]); free(p);
    }
    CHECK(minik_heap_pages() == before && !minik_heap_live_bytes());
    p = malloc(16); CHECK(p); p[0] = 17;
    CHECK(!realloc(p, SIZE_MAX) && errno == ENOMEM && p[0] == 17); free(p);
    CHECK(!calloc(SIZE_MAX, 2) && errno == ENOMEM);
    char buf[128];
    CHECK(snprintf(buf, 5, "%s", "abcdef") == 6 && !strcmp(buf, "abcd"));
    CHECK(snprintf(buf, sizeof(buf), "%+08d/%zu/%lld", -12, (size_t)42,
                   (-9223372036854775807LL - 1)) == 32);
    CHECK(!strcmp(buf, "-0000012/42/-9223372036854775808"));
    CHECK(snprintf(buf, sizeof(buf), "%f", 1.0) == 8 && !strcmp(buf, "1.000000"));
    CHECK(setenv("C_PORT", "actual value", 1) == 0);
    CHECK(!strcmp(getenv("C_PORT"), "actual value"));
    CHECK(unsetenv("C_PORT") == 0 && !getenv("C_PORT"));
    double value = strtod("-12.5e2", NULL), whole;
    int exponent;
    CHECK(value == -1250 && pow(2, 10) == 1024 && sqrt(81) == 9);
    CHECK(pow(9, 0.5) == 3);
    for (size_t i = 0; i < sizeof(pow_cases) / sizeof(pow_cases[0]); ++i)
        CHECK(pow(pow_cases[i].x, pow_cases[i].y) == pow_cases[i].expected);
    CHECK(floor(-1.25) == -2 && ceil(-1.25) == -1);
    CHECK(fmod(-7.5, 2) == -1.5 && modf(-1.25, &whole) == -0.25 && whole == -1);
    CHECK(frexp(8, &exponent) == 0.5 && exponent == 4 && ldexp(0.5, 4) == 8);
    int fd = open("/data/resize", O_RDWR | O_CREAT | O_TRUNC, 0644u); CHECK(fd >= 0);
    CHECK(write(fd, "abcdef", 6) == 6 && dup2(fd, 15) == 15);
    CHECK(ftruncate(fd, 2) == 0 && lseek(15, 0, SEEK_CUR) == 6);
    CHECK(ftruncate(15, 9000) == 0 && lseek(fd, 0, SEEK_CUR) == 6);
    CHECK(lseek(fd, 0, SEEK_SET) == 0 && read(fd, buf, 8) == 8);
    CHECK(!memcmp(buf, "ab\0\0\0\0\0\0", 8));
    CHECK(lseek(fd, 8995, SEEK_SET) == 8995 && read(fd, buf, 8) == 5);
    CHECK(!memcmp(buf, "\0\0\0\0\0", 5));
    CHECK(ftruncate(fd, 2097153) < 0 && errno == EFBIG);
    struct stat info; CHECK(!fstat(fd, &info) && info.st_size == 9000);
    CHECK(!fsync(fd) && !close(15) && !close(fd));
    CHECK(ftruncate(-1, 1) < 0 && errno == EBADF);
    int pair[2]; CHECK(!pipe(pair));
    CHECK(ftruncate(pair[1], 1) < 0 && errno == EINVAL);
    CHECK(fsync(pair[0]) < 0 && errno == EINVAL);
    CHECK(!close(pair[0]) && !close(pair[1]));
    FILE *f = fopen("/data/stdio", "w+"); CHECK(f);
    CHECK(fwrite("one\ntwo", 1, 7, f) == 7 && !fseek(f, 0, SEEK_SET));
    char *line = NULL; size_t cap = 0;
    CHECK(getline(&line, &cap, f) == 4 && !strcmp(line, "one\n"));
    CHECK(getline(&line, &cap, f) == 3 && !strcmp(line, "two") && feof(f) && !ferror(f));
    CHECK(ungetc('x', f) == 'x' && !feof(f) && fgetc(f) == 'x');
    CHECK(getline(&line, &cap, f) < 0 && feof(f) && !ferror(f));
    free(line); CHECK(!fclose(f));
    printf("C foundation: native allocation/stdio/math/env/resize OK heap=%zu peak=%zu\n",
           minik_heap_pages() * 4096, minik_heap_peak_bytes());
    return 0;
}
