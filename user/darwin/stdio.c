/* SPDX-License-Identifier: MIT */
#include <errno.h>
#include <stdarg.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

typedef struct { unsigned char *base; int size; } Buffer;
typedef struct darwin_file {
    unsigned char *position;
    int read_left, write_left;
    short flags, fd;
    Buffer buffer;
    int line_size;
    void *cookie;
    int (*close)(void *);
    int (*read)(void *, char *, int);
    int64_t (*seek)(void *, int64_t, int);
    int (*write)(void *, const char *, int);
    Buffer unget;
    void *extra;
    int unget_left;
    unsigned char unget_bytes[3], byte[1];
    Buffer line_buffer;
    int block_size;
    int64_t offset;
    FILE *native;
    char *line;
    size_t capacity;
    int owned;
} DarwinFile;
_Static_assert(offsetof(DarwinFile, flags) == 16 && offsetof(DarwinFile, fd) == 18 &&
               offsetof(DarwinFile, native) == 152, "Darwin FILE ABI");
static DarwinFile standard[3];
DarwinFile *darwin_stdin = standard, *darwin_stdout = standard + 1, *darwin_stderr = standard + 2;
static int callback_close(void *cookie) { return close(((DarwinFile *)cookie)->fd); }
static int callback_read(void *cookie, char *bytes, int size) {
    return (int)read(((DarwinFile *)cookie)->fd, bytes, size);
}
static int callback_write(void *cookie, const char *bytes, int size) {
    return (int)write(((DarwinFile *)cookie)->fd, bytes, size);
}
static int64_t callback_seek(void *cookie, int64_t offset, int whence) {
    return lseek(((DarwinFile *)cookie)->fd, offset, whence);
}
static int sync(DarwinFile *f, int result) {
    if (feof(f->native)) f->flags |= 0x20;
    if (ferror(f->native)) f->flags |= 0x40;
    f->read_left = f->write_left = 0;
    return result;
}
static void direction(DarwinFile *f, int mode) {
    if (f->flags & 0x10) f->flags = (f->flags & ~12) | mode;
}
static void initialize(DarwinFile *f, FILE *native, const char *mode) {
    *f = (DarwinFile){0};
    f->native = native; f->fd = fileno(native);
    f->flags = 2 | (strchr(mode, '+') ? 0x10 : (*mode == 'r' ? 4 : 8));
    f->position = f->byte; f->buffer.base = f->byte; f->buffer.size = 1;
    f->cookie = f; f->close = callback_close; f->read = callback_read;
    f->write = callback_write; f->seek = callback_seek; f->block_size = 4096;
}
void darwin_stdio_init(void) {
    initialize(standard, stdin, "r");
    initialize(standard + 1, stdout, "w");
    initialize(standard + 2, stderr, "w");
}
static DarwinFile *wrap(FILE *native, const char *mode) {
    if (!native) return NULL;
    DarwinFile *f = malloc(sizeof(*f));
    if (!f) { int saved = errno; fclose(native); errno = saved; return NULL; }
    initialize(f, native, mode); f->owned = 1; return f;
}
DarwinFile *darwin_fopen(const char *path, const char *mode) { return wrap(fopen(path, mode), mode); }
DarwinFile *darwin_fdopen(int fd, const char *mode) { return wrap(fdopen(fd, mode), mode); }
int darwin_fclose(DarwinFile *f) {
    if (!f || !f->flags) { errno = EBADF; return EOF; }
    int result = fclose(f->native);
    free(f->line); f->line = NULL; f->flags = 0;
    if (f->owned) free(f);
    return result;
}
int darwin_fflush(DarwinFile *f) {
    if (!f) return fflush(NULL);
    return sync(f, fflush(f->native));
}
int darwin_fileno(DarwinFile *f) { return fileno(f->native); }
int darwin_ferror(DarwinFile *f) { return !!(sync(f, 0), f->flags & 0x40); }
int darwin_feof(DarwinFile *f) { return !!(sync(f, 0), f->flags & 0x20); }
void darwin_clearerr(DarwinFile *f) { clearerr(f->native); f->flags &= ~(0x20 | 0x40); }
int darwin_fgetc(DarwinFile *f) { direction(f, 4); return sync(f, fgetc(f->native)); }
int darwin_fputc(int c, DarwinFile *f) { direction(f, 8); return sync(f, fputc(c, f->native)); }
int darwin_putchar(int c) { return darwin_fputc(c, darwin_stdout); }
int darwin_getchar(void) { return darwin_fgetc(darwin_stdin); }
unsigned darwin_getwc(DarwinFile *f) {
    int byte = darwin_fgetc(f);
    if (byte == EOF) return (unsigned)-1;
    if (byte > 127) { errno = EILSEQ; f->flags |= 0x40; return (unsigned)-1; }
    return (unsigned)byte;
}
int darwin_fputs(const char *text, DarwinFile *f) { direction(f, 8); return sync(f, fputs(text, f->native)); }
int darwin_puts(const char *text) {
    if (fputs(text, stdout) == EOF) return sync(darwin_stdout, EOF);
    return sync(darwin_stdout, fputc('\n', stdout) == EOF ? EOF : 0);
}
int darwin_ungetc(int c, DarwinFile *f) {
    int result = ungetc(c, f->native);
    if (result != EOF) f->flags &= ~0x20;
    return sync(f, result);
}
size_t darwin_fread(void *bytes, size_t size, size_t count, DarwinFile *f) {
    direction(f, 4);
    size_t result = fread(bytes, size, count, f->native); sync(f, 0); return result;
}
size_t darwin_fwrite(const void *bytes, size_t size, size_t count, DarwinFile *f) {
    direction(f, 8);
    size_t result = fwrite(bytes, size, count, f->native); sync(f, 0); return result;
}
char *darwin_fgets(char *bytes, int size, DarwinFile *f) {
    direction(f, 4);
    char *result = fgets(bytes, size, f->native); sync(f, 0); return result;
}
char *darwin_fgetln(DarwinFile *f, size_t *length) {
    direction(f, 4);
    ssize_t result = getline(&f->line, &f->capacity, f->native); sync(f, 0);
    *length = result < 0 ? 0 : (size_t)result;
    return result < 0 ? NULL : f->line;
}
ssize_t darwin_getline(char **line, size_t *capacity, DarwinFile *f) {
    direction(f, 4);
    ssize_t result = getline(line, capacity, f->native);
    sync(f, 0);
    return result;
}
int darwin_vfprintf(DarwinFile *f, const char *format, va_list args) {
    direction(f, 8);
    return sync(f, vfprintf(f->native, format, args));
}
int darwin_fprintf(DarwinFile *f, const char *format, ...) {
    va_list args; va_start(args, format);
    int result = darwin_vfprintf(f, format, args); va_end(args); return result;
}
int darwin_printf(const char *format, ...) {
    va_list args; va_start(args, format);
    int result = darwin_vfprintf(darwin_stdout, format, args); va_end(args); return result;
}
int darwin_vprintf(const char *format, va_list args) { return darwin_vfprintf(darwin_stdout, format, args); }
int darwin_fseek(DarwinFile *f, long offset, int whence) {
    int result = fseek(f->native, offset, whence);
    if (!result) f->flags &= ~0x20;
    return sync(f, result);
}
long darwin_ftell(DarwinFile *f) { return ftell(f->native); }
int darwin_setvbuf(DarwinFile *f, char *buffer, int mode, size_t size) {
    return sync(f, setvbuf(f->native, buffer, mode, size));
}
void darwin_setbuf(DarwinFile *f, char *buffer) {
    if (darwin_setvbuf(f, buffer, buffer ? _IOFBF : _IONBF, BUFSIZ) < 0)
        fputs("darwin: buffered stdio is unsupported\n", stderr);
}
