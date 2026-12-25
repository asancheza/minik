/* SPDX-License-Identifier: MIT */
#include "minik-dirent.h"
#include <errno.h>
#include <minik.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
extern long minik_c_syscall(unsigned long, unsigned long, unsigned long,
                            unsigned long, unsigned long);
DIR *opendir(const char *path) {
    struct stat st;
    char normalized[MINIK_PATH_MAX + 1];
    size_t length = strlen(path);
    if (length > MINIK_PATH_MAX) { errno = ENAMETOOLONG; return NULL; }
    strcpy(normalized, path);
    /* Vim's glob walker passes a trailing slash; Minik paths are canonical. */
    while (length > 1 && normalized[length - 1] == '/') normalized[--length] = 0;
    if (stat(normalized, &st) < 0) return NULL;
    if (!S_ISDIR(st.st_mode)) { errno = ENOTDIR; return NULL; }
    DIR *dir = calloc(1, sizeof(*dir));
    if (dir) strcpy(dir->path, normalized);
    return dir;
}
struct dirent *readdir(DIR *dir) {
    struct { unsigned char name[48]; uint64_t kind, size; } entry;
    _Static_assert(sizeof(entry) == 64, "native DirectoryEntry layout");
    if (!dir) { errno = EBADF; return NULL; }
    long result = minik_c_syscall(7, (uintptr_t)dir->path, strlen(dir->path),
                                 dir->index, (uintptr_t)&entry);
    if (result < 0) {
        perror("Vim: Minik directory read");
        return NULL;
    }
    if (!result) return NULL;
    memcpy(dir->entry.d_name, entry.name, 48);
    dir->entry.d_name[48] = 0;
    ++dir->index;
    return &dir->entry;
}
int closedir(DIR *dir) {
    if (!dir) { errno = EBADF; return -1; }
    free(dir);
    return 0;
}
char *strtok(char *text, const char *delimiters) {
    static char *next;
    if (text) next = text;
    if (!next) return NULL;
    next += strspn(next, delimiters);
    if (!*next) { next = NULL; return NULL; }
    char *start = next;
    next += strcspn(next, delimiters);
    if (*next) *next++ = 0;
    else next = NULL;
    return start;
}
