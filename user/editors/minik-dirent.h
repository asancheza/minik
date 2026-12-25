/* SPDX-License-Identifier: MIT */
#ifndef MINIK_EDITOR_DIRENT_H
#define MINIK_EDITOR_DIRENT_H
#include <stddef.h>
struct dirent { char d_name[49]; };
typedef struct {
    char path[129];
    size_t index;
    struct dirent entry;
} DIR;
DIR *opendir(const char *);
struct dirent *readdir(DIR *);
int closedir(DIR *);
char *strtok(char *, const char *);
#endif
