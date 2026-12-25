/* SPDX-License-Identifier: MIT */
#ifndef MINIK_SYS_STAT_H
#define MINIK_SYS_STAT_H
#include <sys/types.h>
#define S_IFMT 0170000
#define S_IFREG 0100000
#define S_IFDIR 0040000
#define S_ISREG(mode) (((mode) & S_IFMT) == S_IFREG)
#define S_ISDIR(mode) (((mode) & S_IFMT) == S_IFDIR)
/* Only fields backed by the native filesystem; not a POSIX struct ABI. */
struct stat {
    unsigned long st_ino;
    off_t st_size;
    mode_t st_mode;
    uid_t st_uid;
    gid_t st_gid;
};
int stat(const char *path, struct stat *out);
int fstat(int fd, struct stat *out);
int mkdir(const char *path, mode_t mode);
int chmod(const char *path, mode_t mode);
#endif
