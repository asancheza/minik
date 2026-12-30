#ifndef MINIK_SSH_PORT_H
#define MINIK_SSH_PORT_H
#include <stdlib.h>
#include <stdio.h>
#include <string.h>
#include <time.h>
#include <errno.h>
#include <sys/time.h>
#include <sys/select.h>
#include <sys/socket.h>
struct mbedtls_pk_context;

void *minik_ssh_malloc(size_t);
void *minik_ssh_calloc(size_t, size_t);
void *minik_ssh_realloc(void *, size_t);
void minik_ssh_free(void *);
int minik_ssh_snprintf(char *, size_t, const char *, ...);
time_t minik_ssh_time(time_t *);
int minik_ssh_gettimeofday(struct timeval *, void *);
int minik_ssh_select(int, fd_set *, fd_set *, fd_set *, struct timeval *);
ssize_t minik_ssh_send(int, const void *, size_t, int);
ssize_t minik_ssh_recv(int, void *, size_t, int);
int *minik_ssh_errno_location(void);
void minik_ssh_abort(int);
size_t minik_ssh_strlen(const char *);
int minik_ssh_strcmp(const char *, const char *);
int minik_ssh_strncmp(const char *, const char *, size_t);
char *minik_ssh_strchr(const char *, int);
char *minik_ssh_strstr(const char *, const char *);
void *minik_ssh_memchr(const void *, int, size_t);
long minik_ssh_strtol(const char *, char **, int);
FILE *minik_ssh_no_fopen(const char *, const char *);
int minik_ssh_no_fclose(FILE *);
char *minik_ssh_no_fgets(char *, int, FILE *);
size_t minik_ssh_no_fread(void *, size_t, size_t, FILE *);
int minik_ssh_no_feof(FILE *);
void minik_ssh_no_rewind(FILE *);
int minik_ssh_no_fprintf(FILE *, const char *, ...);
extern FILE *minik_ssh_no_stderr;
int mbedtls_pk_load_file(const char *, unsigned char **, size_t *);
int mbedtls_pk_parse_keyfile(struct mbedtls_pk_context *, const char *, const char *,
                            int (*)(void *, unsigned char *, size_t), void *);

#define malloc minik_ssh_malloc
#define calloc minik_ssh_calloc
#define realloc minik_ssh_realloc
#define free minik_ssh_free
#define snprintf minik_ssh_snprintf
#define time minik_ssh_time
#define gettimeofday minik_ssh_gettimeofday
#define difftime(a, b) ((long)((a) - (b)))
#define select minik_ssh_select
#define send minik_ssh_send
#define recv minik_ssh_recv
#define __errno_location minik_ssh_errno_location
#define strlen minik_ssh_strlen
#define strcmp minik_ssh_strcmp
#define strncmp minik_ssh_strncmp
#define strchr minik_ssh_strchr
#define strstr minik_ssh_strstr
#define memchr minik_ssh_memchr
#define strtol minik_ssh_strtol
#define fopen minik_ssh_no_fopen
#define fclose minik_ssh_no_fclose
#define fgets minik_ssh_no_fgets
#define fread minik_ssh_no_fread
#define feof minik_ssh_no_feof
#define rewind minik_ssh_no_rewind
#define fprintf minik_ssh_no_fprintf
#undef stderr
#define stderr minik_ssh_no_stderr
#endif
