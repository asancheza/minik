#ifndef MINIK_TMUX_SYS_STAT_H
#define MINIK_TMUX_SYS_STAT_H
#include_next <sys/stat.h>
#define S_IRWXU 0700
#define S_IRWXG 0070
#define S_IRWXO 0007
int lstat(const char *, struct stat *);
#endif
