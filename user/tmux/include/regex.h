#ifndef MINIK_TMUX_REGEX_H
#define MINIK_TMUX_REGEX_H
#include <stddef.h>
typedef long regoff_t;
typedef struct {
    size_t re_nsub;
    void *implementation;
} regex_t;
typedef struct { regoff_t rm_so, rm_eo; } regmatch_t;
#define REG_EXTENDED 1
#define REG_ICASE 2
#define REG_NOSUB 4
#define REG_NEWLINE 8
#define REG_NOTBOL 1
#define REG_NOTEOL 2
#define REG_NOMATCH 1
#define REG_ENOSYS 17
int regcomp(regex_t *, const char *, int);
int regexec(const regex_t *, const char *, size_t, regmatch_t[], int);
size_t regerror(int, const regex_t *, char *, size_t);
void regfree(regex_t *);
#endif
