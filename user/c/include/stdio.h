/* SPDX-License-Identifier: MIT */
#ifndef MINIK_STDIO_H
#define MINIK_STDIO_H
#include <stddef.h>
#include <stdarg.h>
#include <sys/types.h>
#define EOF (-1)
#define BUFSIZ 1024
#define SEEK_SET 0
#define SEEK_CUR 1
#define SEEK_END 2
#define _IONBF 2
#define _IOLBF 1
#define _IOFBF 0
typedef struct minik_file FILE;
extern FILE *stdin, *stdout, *stderr;
FILE *fopen(const char *, const char *);
FILE *fdopen(int, const char *);
int fclose(FILE *);
int fflush(FILE *);
int fileno(FILE *);
int feof(FILE *);
int ferror(FILE *);
void clearerr(FILE *);
int fgetc(FILE *);
int getc(FILE *);
int getchar(void);
int ungetc(int, FILE *);
int fputc(int, FILE *);
int putc(int, FILE *);
int putchar(int);
size_t fread(void *restrict, size_t, size_t, FILE *restrict);
size_t fwrite(const void *restrict, size_t, size_t, FILE *restrict);
char *fgets(char *restrict, int, FILE *restrict);
int fputs(const char *restrict, FILE *restrict);
ssize_t getdelim(char **restrict, size_t *restrict, int, FILE *restrict);
ssize_t getline(char **restrict, size_t *restrict, FILE *restrict);
int fseek(FILE *, long, int);
long ftell(FILE *);
void rewind(FILE *);
int setvbuf(FILE *restrict, char *restrict, int, size_t);
int vfprintf(FILE *restrict, const char *restrict, va_list);
int fprintf(FILE *restrict, const char *restrict, ...);
int vprintf(const char *restrict, va_list);
int printf(const char *restrict, ...);
int vsnprintf(char *restrict, size_t, const char *restrict, va_list);
int snprintf(char *restrict, size_t, const char *restrict, ...);
int vsprintf(char *restrict, const char *restrict, va_list);
int sprintf(char *restrict, const char *restrict, ...);
int puts(const char *text);
void perror(const char *label);
int rename(const char *oldpath, const char *newpath);
#endif
