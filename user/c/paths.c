/* SPDX-License-Identifier: MIT */
#include <errno.h>
#include <libgen.h>
#include <minik.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

char *basename(char *path) {
    static char dot[] = ".", root[] = "/";
    if (!path || !*path) return dot;
    size_t len = strlen(path);
    while (len > 1 && path[len - 1] == '/') path[--len] = 0;
    if (len == 1 && path[0] == '/') return root;
    char *last = strrchr(path, '/'); return last ? last + 1 : path;
}
char *dirname(char *path) {
    static char dot[] = ".", root[] = "/";
    if (!path || !*path) return dot;
    size_t len = strlen(path);
    while (len && path[len - 1] == '/') --len;
    while (len && path[len - 1] != '/') --len;
    while (len && path[len - 1] == '/') --len;
    if (!len) return path[0] == '/' ? root : dot;
    path[len] = 0; return path;
}
char *realpath(const char *restrict path, char *restrict resolved) {
    if (!path) { errno = EFAULT; return NULL; }
    if (!*path) { errno = ENOENT; return NULL; }
    char absolute[MINIK_PATH_MAX + 1], out[MINIK_PATH_MAX + 1] = "/";
    size_t n = strnlen(path, MINIK_PATH_MAX + 1);
    if (n > MINIK_PATH_MAX) { errno = ENAMETOOLONG; return NULL; }
    if (*path == '/') memcpy(absolute, path, n + 1);
    else {
        if (!getcwd(absolute, sizeof(absolute))) return NULL;
        size_t cwd = strlen(absolute);
        if (cwd + 1 + n > MINIK_PATH_MAX) { errno = ENAMETOOLONG; return NULL; }
        if (cwd > 1) absolute[cwd++] = '/';
        memcpy(absolute + cwd, path, n + 1);
    }
    size_t length = 1;
    const char *p = absolute;
    while (*p) {
        while (*p == '/') ++p;
        if (!*p) break;
        const char *start = p;
        while (*p && *p != '/') ++p;
        size_t part = (size_t)(p - start);
        if (part == 1 && start[0] == '.') continue;
        if (part == 2 && start[0] == '.' && start[1] == '.') {
            if (length > 1) {
                while (length > 1 && out[length - 1] != '/') --length;
                if (length > 1) --length;
                out[length] = 0;
            }
            continue;
        }
        if (part > 47) { errno = ENAMETOOLONG; return NULL; }
        if (length > 1) out[length++] = '/';
        memcpy(out + length, start, part); length += part; out[length] = 0;
        struct stat info;
        if (stat(out, &info) < 0) return NULL;
        if (*p && !S_ISDIR(info.st_mode)) { errno = ENOTDIR; return NULL; }
    }
    struct stat info;
    if (stat(out, &info) < 0) return NULL;
    if (!resolved) { resolved = malloc(length + 1); if (!resolved) return NULL; }
    memcpy(resolved, out, length + 1); return resolved;
}
int access(const char *path, int mode) {
    if (mode & ~(R_OK | W_OK | X_OK)) { errno = EINVAL; return -1; }
    if (mode) { errno = ENOTSUP; return -1; }
    struct stat info;
    return stat(path, &info);
}
int mkstemp(char *path) {
    (void)path;
    /* No atomic exclusive-create ABI: do not check-then-create unsafely. */
    errno = ENOTSUP; return -1;
}
