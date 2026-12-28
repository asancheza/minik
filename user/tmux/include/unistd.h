/* SPDX-License-Identifier: MIT */
#ifndef MINIK_TMUX_UNISTD_H
#define MINIK_TMUX_UNISTD_H
#include_next <unistd.h>
#undef no_argument
#undef required_argument
#undef optional_argument
int dup(int);
int getdtablesize(void);
int getdtablecount(void);
uid_t getuid(void);
uid_t geteuid(void);
gid_t getgid(void);
gid_t getegid(void);
int getpeereid(int, uid_t *, gid_t *);
pid_t getppid(void);
pid_t setsid(void);
int setpgid(pid_t, pid_t);
pid_t tcgetpgrp(int);
int tcsetpgrp(int, pid_t);
int usleep(unsigned int);
int getpagesize(void);
long sysconf(int);
#define _SC_OPEN_MAX 1
#define _SC_PAGESIZE 2
int execvp(const char *, char *const []);
int execl(const char *, const char *, ...);
pid_t fork(void);
char *ttyname(int);
int gethostname(char *, size_t);
#endif
