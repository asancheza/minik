/* SPDX-License-Identifier: MIT
 * Native extraction adapter for the pinned upstream MiniZip/miniunz.
 */
#include <stdio.h>
#include <stdarg.h>
#include <fcntl.h>
#include <unistd.h>
#include <sys/stat.h>
#include <errno.h>
static int unsupported_prompt(const char *format, ...) {
    (void)format;
    fprintf(stderr, "unzip: interactive overwrite is unsupported; use -o\n");
    return EOF;
}
#define scanf unsupported_prompt
#define main minik_upstream_main
#include "contrib/minizip/miniunz.c"
#undef main
#undef scanf

/* Minik has no symlinks; reject foreign separators and non-regular entries. */
static int safe_name(const char *name, size_t n) {
    size_t start = 0, i;
    if (!n || n >= 128 || name[0] == '/') return 0;
    for (i = 0; i <= n; ++i) {
        if (i < n && (name[i] == '\\' || name[i] == ':' || !name[i] ||
                      (unsigned char)name[i] < 32)) return 0;
        if (i == n || name[i] == '/') {
            size_t length = i - start;
            if ((!length && i != n) || length > 47 ||
                (length == 1 && name[start] == '.') ||
                (length == 2 && name[start] == '.' && name[start + 1] == '.'))
                return 0;
            start = i + 1;
        }
    }
    return 1;
}

static int directories(char *path, int directory) {
    struct stat info;
    for (char *p = path; *p; ++p) {
        if (*p != '/') continue;
        *p = 0;
        if (stat(path, &info)) {
            if (errno != ENOENT || mkdir(path, 0755)) {
                *p = '/'; return 1;
            }
        } else if (!S_ISDIR(info.st_mode)) {
            *p = '/'; return 1;
        }
        *p = '/';
    }
    if (directory && path[strlen(path) - 1] != '/') {
        if (stat(path, &info)) return errno != ENOENT || mkdir(path, 0755);
        return !S_ISDIR(info.st_mode);
    }
    return 0;
}

static int extract_current(unzFile zip, const char *root, int overwrite,
                           int test, unsigned long *total) {
    unz_file_info64 info;
    char name[128], target[128];
    unsigned char buffer[8192];
    FILE *out = NULL;
    int fd = -1, status = 0, count, directory;
    unsigned long written = 0;
    if (unzGetCurrentFileInfo64(zip, &info, name, sizeof(name), NULL, 0, NULL, 0)
        != UNZ_OK) return 1;
    if (info.size_filename >= sizeof(name) ||
        !safe_name(name, info.size_filename) ||
        strlen(name) != info.size_filename ||
        (info.flag & 1) ||
        (info.compression_method != 0 && info.compression_method != Z_DEFLATED) ||
        info.uncompressed_size > 2097152UL - *total) {
        fprintf(stderr, "unzip: unsafe, unsupported or oversized entry\n");
        return 1;
    }
    unsigned mode = (unsigned)(info.external_fa >> 16) & 0170000;
    directory = name[info.size_filename - 1] == '/';
    if (mode && mode != (directory ? 0040000U : 0100000U)) {
        fprintf(stderr, "unzip: unsupported entry type: %s\n", name);
        return 1;
    }
    if ((root && strlen(root) + 1 + info.size_filename >= sizeof(target)) ||
        (!root && info.size_filename >= sizeof(target))) return 1;
    if (root) snprintf(target, sizeof(target), "%s/%s", root, name);
    else strcpy(target, name);
    if (!test && directories(target, directory)) {
        perror(target); return 1;
    }
    if (unzOpenCurrentFile(zip) != UNZ_OK) return 1;
    if (!test && !directory) {
        fd = open(target, O_WRONLY | O_CREAT | (overwrite ? O_TRUNC : O_EXCL), 0644);
        if (fd < 0) { perror(target); status = 1; }
        else if (!(out = fdopen(fd, "wb"))) {
            perror(target); close(fd); status = 1;
        }
    }
    while (!status && (count = unzReadCurrentFile(zip, buffer, sizeof(buffer))) > 0) {
        if ((unsigned)count > 2097152UL - *total ||
            (unsigned)count > info.uncompressed_size - written ||
            (directory && count)) {
            fprintf(stderr, "unzip: output limit or inconsistent size: %s\n", name);
            status = 1; break;
        }
        *total += (unsigned)count;
        written += (unsigned)count;
        if (out && fwrite(buffer, 1, (unsigned)count, out) != (unsigned)count) {
            perror(target); status = 1;
        }
    }
    if (!status && (count < 0 || written != info.uncompressed_size)) status = 1;
    if (unzCloseCurrentFile(zip) != UNZ_OK) status = 1;
    if (out && fclose(out)) status = 1;
    if (status) {
        fprintf(stderr, "unzip: failed CRC, input or output: %s\n", name);
        if (fd >= 0 && unlink(target)) perror(target);
    }
    return status;
}

int main(int argc, char **argv) {
    const char *archive = NULL, *root = NULL;
    int list = 0, test = 0, overwrite = 0, status = 0;
    unz_global_info64 global;
    struct stat info;
    unsigned long total = 0;
    for (int i = 1; i < argc; ++i) {
        if (!strcmp(argv[i], "-l")) list = 1;
        else if (!strcmp(argv[i], "-t")) test = 1;
        else if (!strcmp(argv[i], "-o")) overwrite = 1;
        else if (!strcmp(argv[i], "-d") && i + 1 < argc) root = argv[++i];
        else if (argv[i][0] == '-' || archive) {
            fprintf(stderr, "usage: unzip [-l|-t] [-o] [-d directory] archive.zip\n");
            return 1;
        } else archive = argv[i];
    }
    if (!archive || (list && test) || strlen(archive) >= 128 ||
        stat(archive, &info) || !S_ISREG(info.st_mode) ||
        info.st_size > 2097152) {
        fprintf(stderr, "unzip: missing, invalid or oversized archive\n");
        return 1;
    }
    unzFile zip = unzOpen64(archive);
    if (!zip) { fprintf(stderr, "unzip: invalid archive\n"); return 1; }
    if (unzGetGlobalInfo64(zip, &global) != UNZ_OK || global.number_entry > 32)
        status = 1;
    if (!status && root && !list && !test) {
        if (!safe_name(root, strlen(root))) status = 1;
        else {
            char path[128];
            strcpy(path, root);
            status = directories(path, 1);
        }
    }
    if (!status && list) status = do_list(zip);
    else if (!status) {
        for (ZPOS64_T i = 0; i < global.number_entry; ++i) {
            if (extract_current(zip, root, overwrite, test, &total)) {
                status = 1; break;
            }
            if (i + 1 < global.number_entry && unzGoToNextFile(zip) != UNZ_OK) {
                status = 1; break;
            }
        }
    }
    if (unzClose(zip) != UNZ_OK) status = 1;
    if (status) fprintf(stderr, "unzip: archive operation failed\n");
    return status;
}
