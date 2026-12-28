/* SPDX-License-Identifier: MIT
 * Native CLI adapter for the pinned, hardened upstream zlib minigzip.
 */
#include <fcntl.h>
#include <unistd.h>
#include <sys/stat.h>
#include "bounds.h"
#define main minik_upstream_main
#include "test/minigzip.c"
#undef main

static int process(const char *name, int decompress, int copy, int keep,
                   int force, int test, const char *mode) {
    char target[128];
    int owned = name && strcmp(name, "-");
    int fd = -1, status = 0, created = 0;
    FILE *plain = NULL;
    gzFile compressed = NULL;
    struct stat info;
    size_t n = owned ? strlen(name) : 0;
    if (owned && (n >= 128 || stat(name, &info) ||
                  !S_ISREG(info.st_mode) || info.st_size > 2097152)) {
        fprintf(stderr, "%s: invalid, absent or oversized input: %s\n", prog, name);
        return 1;
    }
    if (!owned) copy = 1;
    if (!copy && !test) {
        if (decompress) {
            if (n <= 3 || strcmp(name + n - 3, ".gz")) {
                fprintf(stderr, "%s: expected .gz suffix: %s\n", prog, name);
                return 1;
            }
            memcpy(target, name, n - 3);
            target[n - 3] = 0;
        } else {
            if (n + 3 >= sizeof(target)) {
                fprintf(stderr, "%s: output path too long\n", prog);
                return 1;
            }
            snprintf(target, sizeof(target), "%s.gz", name);
        }
        fd = open(target, O_WRONLY | O_CREAT | (force ? O_TRUNC : O_EXCL), 0644);
        if (fd < 0) { perror(target); return 1; }
        created = 1;
    }
    if (decompress) {
        compressed = owned ? gzopen(name, "rb") : gzdopen(0, "rb");
        plain = test ? NULL : (created ? fdopen(fd, "wb") : stdout);
        compression_bounds(owned ? -1 : 0, test ? -1 : (created ? fd : 1));
        if (!compressed || (!test && !plain)) status = 1;
        else if (test) {
            unsigned char buffer[BUFLEN];
            unsigned long total = 0;
            int count, err;
            if (gzdirect(compressed)) status = 1;
            while (!status && (count = gzread(compressed, buffer, sizeof(buffer))) > 0) {
                if ((unsigned)count > 2097152UL - total) status = 1;
                else total += (unsigned)count;
            }
            gzerror(compressed, &err);
            if (err != Z_OK && err != Z_STREAM_END) status = 1;
        } else status = gz_uncompress(compressed, plain);
    } else {
        plain = owned ? fopen(name, "rb") : stdin;
        compressed = gzdopen(created ? fd : 1, mode);
        compression_bounds(plain ? fileno(plain) : -1, created ? fd : 1);
        if (!plain || !compressed) status = 1;
        else status = gz_compress(plain, compressed);
    }
    if (compressed && gzclose(compressed) != Z_OK) status = 1;
    if (!compressed && created && !decompress && close(fd)) status = 1;
    if (plain) {
        if ((decompress && created) || (!decompress && owned)) {
            if (fclose(plain)) status = 1;
        } else if (decompress && fflush(plain)) status = 1;
    } else if (decompress && created && close(fd)) status = 1;
    if (status) {
        fprintf(stderr, "%s: failed: %s\n", prog, owned ? name : "standard input");
        if (created && unlink(target)) perror(target);
    } else if (created && !keep && unlink(name)) {
        perror(name);
        status = 1;
    }
    return status;
}

int main(int argc, char **argv) {
    int decompress, copy = 0, keep = 0, force = 0, test = 0, i = 1, status = 0;
    char mode[] = "wb6";
    const char *base = strrchr(argv[0], '/');
    prog = argv[0];
    base = base ? base + 1 : argv[0];
    decompress = !strcmp(base, "gunzip");
    for (; i < argc && argv[i][0] == '-' && argv[i][1]; ++i) {
        const char *p = argv[i] + 1;
        if (!strcmp(p, "-")) { ++i; break; }
        for (; *p; ++p) {
            if (*p == 'c') copy = 1;
            else if (*p == 'd') decompress = 1;
            else if (*p == 'k') keep = 1;
            else if (*p == 'f') force = 1;
            else if (*p == 't') test = decompress = 1;
            else if (*p >= '1' && *p <= '9') mode[2] = *p;
            else {
                fprintf(stderr, "usage: %s [-cdkft1..9] [--] [files...]\n", prog);
                return 1;
            }
        }
    }
    if (i == argc) return process(NULL, decompress, 1, keep, force, test, mode);
    /* gzclose owns its descriptor; stdout must survive multiple members. */
    for (; i < argc; ++i) {
        if (copy && !decompress && i + 1 < argc) {
            fprintf(stderr, "%s: compression to stdout accepts one input\n", prog);
            return 1;
        }
        status |= process(argv[i], decompress, copy, keep, force, test, mode);
    }
    return status;
}
