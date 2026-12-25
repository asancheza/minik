/* SPDX-License-Identifier: MIT */
#include <errno.h>
#include <fcntl.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

/* Unbuffered descriptor streams: EOF and I/O failure are independent. */
struct minik_file {
    int fd, readable, writable, eof, error, pushed, owned, closed;
};
static FILE standard[3] = {
    {0, 1, 0, 0, 0, -1, 0, 0},
    {1, 0, 1, 0, 0, -1, 0, 0},
    {2, 0, 1, 0, 0, -1, 0, 0}
};
FILE *stdin = &standard[0], *stdout = &standard[1], *stderr = &standard[2];

static int stream_error(FILE *f, int error) {
    if (f) f->error = 1;
    errno = error;
    return EOF;
}
static int valid(FILE *f) {
    if (!f || f->closed) return stream_error(f, EBADF);
    return 0;
}
static int mode_flags(const char *mode) {
    if (!mode || !*mode) { errno = EINVAL; return -1; }
    int flags;
    switch (*mode++) {
    case 'r': flags = O_RDONLY; break;
    case 'w': flags = O_WRONLY | O_CREAT | O_TRUNC; break;
    case 'a': flags = O_WRONLY | O_CREAT | O_APPEND; break;
    default: errno = EINVAL; return -1;
    }
    int plus = 0, binary = 0;
    while (*mode) {
        if (*mode == '+' && !plus) { plus = 1; flags = (flags & ~O_ACCMODE) | O_RDWR; }
        else if (*mode == 'b' && !binary) binary = 1;
        else { errno = EINVAL; return -1; }
        ++mode;
    }
    return flags;
}
static FILE *new_stream(int fd, int flags) {
    FILE *f = malloc(sizeof(*f));
    if (!f) return NULL;
    *f = (FILE){fd, (flags & O_ACCMODE) != O_WRONLY,
                (flags & O_ACCMODE) != O_RDONLY, 0, 0, -1, 1, 0};
    return f;
}
FILE *fopen(const char *path, const char *mode) {
    int flags = mode_flags(mode);
    if (flags < 0) return NULL;
    int fd = open(path, flags, (mode_t)0644);
    if (fd < 0) return NULL;
    FILE *f = new_stream(fd, flags);
    if (!f) { int saved = errno; close(fd); errno = saved; }
    return f;
}
FILE *fdopen(int fd, const char *mode) {
    int flags = mode_flags(mode);
    if (flags < 0) return NULL;
    /* No descriptor flag query exists yet: don't silently fabricate append. */
    if (flags & O_APPEND) { errno = ENOTSUP; return NULL; }
    if (fd < 0 || dup2(fd, fd) < 0) { errno = EBADF; return NULL; }
    return new_stream(fd, flags);
}
int fflush(FILE *f) {
    if (!f) return 0; /* All output is written immediately. */
    if (valid(f) < 0) return EOF;
    if (f->error) return EOF;
    return 0;
}
int fclose(FILE *f) {
    if (valid(f) < 0) return EOF;
    int result = close(f->fd);
    f->closed = 1;
    if (f->owned) free(f);
    return result < 0 ? EOF : 0;
}
int fileno(FILE *f) { return valid(f) < 0 ? -1 : f->fd; }
int feof(FILE *f) { return f && f->eof; }
int ferror(FILE *f) { return f && f->error; }
void clearerr(FILE *f) { if (f) { f->error = 0; f->eof = 0; } }
int fgetc(FILE *f) {
    unsigned char byte;
    if (valid(f) < 0) return EOF;
    if (!f->readable) return stream_error(f, EBADF);
    if (f->pushed != EOF) { int c = f->pushed; f->pushed = EOF; return c; }
    if (f->eof) return EOF;
    ssize_t n = read(f->fd, &byte, 1);
    if (n < 0) { f->error = 1; return EOF; }
    if (!n) { f->eof = 1; return EOF; }
    return byte;
}
int getc(FILE *f) { return fgetc(f); }
int getchar(void) { return fgetc(stdin); }
int ungetc(int c, FILE *f) {
    if (valid(f) < 0 || !f->readable || c == EOF || f->pushed != EOF) return EOF;
    f->pushed = (unsigned char)c;
    f->eof = 0;
    return f->pushed;
}
size_t fread(void *restrict ptr, size_t size, size_t count, FILE *restrict f) {
    if (!size || !count) return 0;
    if (valid(f) < 0) return 0;
    if (!f->readable) { stream_error(f, EBADF); return 0; }
    if (count > SIZE_MAX / size) { stream_error(f, EINVAL); return 0; }
    size_t total = size * count, done = 0;
    unsigned char *out = ptr;
    if (f->pushed != EOF) { out[done++] = f->pushed; f->pushed = EOF; }
    while (done < total && !f->eof) {
        ssize_t n = read(f->fd, out + done, total - done);
        if (n < 0) { f->error = 1; break; }
        if (!n) { f->eof = 1; break; }
        done += (size_t)n;
    }
    return done / size;
}
size_t fwrite(const void *restrict ptr, size_t size, size_t count, FILE *restrict f) {
    if (!size || !count) return 0;
    if (valid(f) < 0) return 0;
    if (!f->writable) { stream_error(f, EBADF); return 0; }
    if (count > SIZE_MAX / size) { stream_error(f, EINVAL); return 0; }
    size_t total = size * count, done = 0;
    while (done < total) {
        ssize_t n = write(f->fd, (const char *)ptr + done, total - done);
        if (n < 0) { f->error = 1; break; }
        if (!n) { stream_error(f, EIO); break; }
        done += (size_t)n;
    }
    return done / size;
}
int fputc(int c, FILE *f) {
    unsigned char byte = c;
    return fwrite(&byte, 1, 1, f) == 1 ? byte : EOF;
}
int putc(int c, FILE *f) { return fputc(c, f); }
int putchar(int c) { return fputc(c, stdout); }
int fputs(const char *restrict s, FILE *restrict f) {
    size_t n = strlen(s); return fwrite(s, 1, n, f) == n ? 0 : EOF;
}
char *fgets(char *restrict s, int size, FILE *restrict f) {
    if (size <= 0) { errno = EINVAL; return NULL; }
    int n = 0, c = EOF;
    while (n < size - 1 && (c = fgetc(f)) != EOF) {
        s[n++] = c;
        if (c == '\n') break;
    }
    if (!n && size > 1 && c == EOF) return NULL;
    s[n] = 0; return s;
}
ssize_t getdelim(char **restrict line, size_t *restrict cap, int delim,
                 FILE *restrict f) {
    if (!line || !cap || valid(f) < 0) { errno = EINVAL; return -1; }
    size_t len = 0;
    for (;;) {
        /* Allocate before consuming, so an OOM does not lose the next byte. */
        if (!*line || *cap < len + 2) {
            size_t next = *line ? *cap : 0;
            if (next > SIZE_MAX / 2) { stream_error(f, ENOMEM); return -1; }
            next = next < 128 ? 128 : next * 2;
            char *out = realloc(*line, next);
            if (!out) { f->error = 1; return -1; }
            *line = out; *cap = next;
        }
        int c = fgetc(f);
        if (c == EOF) {
            (*line)[len] = 0;
            return ferror(f) || !len ? -1 : (ssize_t)len;
        }
        (*line)[len++] = c;
        (*line)[len] = 0;
        if ((unsigned char)c == (unsigned char)delim) return (ssize_t)len;
    }
}
ssize_t getline(char **restrict line, size_t *restrict cap, FILE *restrict f) {
    return getdelim(line, cap, '\n', f);
}
int fseek(FILE *f, long offset, int whence) {
    if (valid(f) < 0) return -1;
    if (whence == SEEK_CUR && f->pushed != EOF) {
        if (offset == (-__LONG_MAX__ - 1)) return stream_error(f, EINVAL);
        --offset;
    }
    if (lseek(f->fd, offset, whence) < 0) { f->error = 1; return -1; }
    f->eof = 0; f->pushed = EOF; return 0;
}
long ftell(FILE *f) {
    if (valid(f) < 0) return -1;
    long pos = lseek(f->fd, 0, SEEK_CUR);
    return pos < 0 ? -1 : pos - (f->pushed != EOF);
}
void rewind(FILE *f) { if (!fseek(f, 0, SEEK_SET)) clearerr(f); }
int setvbuf(FILE *restrict f, char *restrict buffer, int mode, size_t size) {
    (void)buffer; (void)size;
    if (valid(f) < 0) return -1;
    if (mode != _IONBF) { errno = ENOTSUP; return -1; }
    return 0;
}
