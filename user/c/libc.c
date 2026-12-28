/* SPDX-License-Identifier: MIT
 * Copyright (c) 2026 asancheza and Minik contributors. See ../../LICENSE.
 */
#include <errno.h>
#include <fcntl.h>
#include <minik.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <unistd.h>

#ifndef MINIK_C_PRIMITIVES_ONLY
int errno;
#endif
typedef unsigned long u64;
_Static_assert(sizeof(u64) == 8 && sizeof(long) == 8 && sizeof(int) == 4,
               "Minik C requires x86_64 LP64");

#ifndef MINIK_C_PRIMITIVES_ONLY
static long call(u64 number, u64 a, u64 b, u64 c, u64 d) {
    register u64 fourth __asm__("r10") = d;
    register u64 result __asm__("rax") = number;
    __asm__ volatile("int $0x80" : "+a"(result)
                     : "D"(a), "S"(b), "d"(c), "r"(fourth) : "memory", "cc");
    return (long)result;
}

static long fail(int error) { errno = error; return -1; }

static int native_error(long result) {
    switch (result) {
    case -1: return EINVAL;
    case -2: return ENOENT;
    case -3: return ENOMEM;
    case -4: return EFBIG;
    case -5: return ENOTDIR;
    case -6: return EISDIR;
    case -7: return EEXIST;
    case -8: return EROFS;
    case -9: case -40: return ESRCH;
    case -11: return EAGAIN;
    case -13: return ETIMEDOUT;
    case -23: return ENOTSUP;
    case -24: return EBADF;
    case -25: return EPIPE;
    case -26: return EMFILE;
    case -41: return EDEADLK;
    case -42: return EBUSY;
    case -80: case -81: case -82: case -83: case -85: return EIO;
    case -84: return ENOSPC;
    case -140: return EACCES;
    case -141: return EDQUOT;
    case -144: return ENOTEMPTY;
    case -145: return EXDEV;
    case -273: return EPIPE;
    case -274: return ENOTTY;
    case -275: return EINTR;
    default: return EIO;
    }
}

static long checked(long result) {
    return result < 0 ? fail(native_error(result)) : result;
}
long minik_c_syscall(u64 number, u64 a, u64 b, u64 c, u64 d) {
    return checked(call(number, a, b, c, d));
}

void *minik_c_pages(size_t count) {
    long result = checked(call(11, count, 0, 0, 0));
    return result < 0 ? NULL : (void *)(u64)result;
}

static long text_length(const char *text, size_t maximum, int too_long) {
    if (!text) return fail(EFAULT);
    for (size_t n = 0; n <= maximum; ++n)
        if (!text[n]) return n ? (long)n : fail(EINVAL);
    return fail(too_long);
}

static long path_call(u64 number, const char *path, u64 c) {
    long length = text_length(path, MINIK_PATH_MAX, ENAMETOOLONG);
    if (length < 0) return -1;
    return checked(call(number, (u64)path, (u64)length, c, 0));
}

#endif

size_t strlen(const char *text) {
    size_t n = 0;
    while (text[n]) ++n;
    return n;
}
int strcmp(const char *a, const char *b) {
    while (*a && *a == *b) { ++a; ++b; }
    return (unsigned char)*a - (unsigned char)*b;
}
int memcmp(const void *a, const void *b, size_t size) {
    const unsigned char *x = a, *y = b;
    for (size_t n = 0; n < size; ++n)
        if (x[n] != y[n]) return x[n] - y[n];
    return 0;
}
void *memcpy(void *restrict to, const void *restrict from, size_t size) {
    unsigned char *x = to;
    const unsigned char *y = from;
    for (size_t n = 0; n < size; ++n) x[n] = y[n];
    return to;
}
void *memmove(void *to, const void *from, size_t size) {
    unsigned char *x = to;
    const unsigned char *y = from;
    if ((u64)x <= (u64)y) {
        for (size_t n = 0; n < size; ++n) x[n] = y[n];
    } else {
        while (size) { --size; x[size] = y[size]; }
    }
    return to;
}
void *memset(void *to, int byte, size_t size) {
    unsigned char *x = to;
    for (size_t n = 0; n < size; ++n) x[n] = (unsigned char)byte;
    return to;
}

#ifndef MINIK_C_PRIMITIVES_ONLY
int open(const char *path, int flags, ...) {
    int allowed = O_ACCMODE | O_CREAT | O_TRUNC | O_APPEND;
#ifndef MINIK_LEGACY_OPEN
    allowed |= O_EXCL;
#endif
    if (flags & ~allowed)
        return (int)fail(ENOTSUP);
    if ((flags & O_EXCL) && !(flags & O_CREAT))
        return (int)fail(EINVAL);
    int access = flags & O_ACCMODE;
    if (access == O_ACCMODE ||
        (access == O_RDONLY && (flags & (O_CREAT | O_TRUNC | O_APPEND))))
        return (int)fail(EINVAL);
    if (flags & O_CREAT) {
        va_list args;
        va_start(args, flags);
        mode_t mode = va_arg(args, mode_t);
        va_end(args);
        /* Retain the legacy atomic 0644 creation contract in this wrapper. */
        if (mode != 0644) return (int)fail(ENOTSUP);
    }
    u64 native = access == O_RDONLY ? 1 : access == O_WRONLY ? 2 : 3;
    if (flags & O_CREAT) native |= 4;
#ifndef MINIK_LEGACY_OPEN
    if (flags & O_EXCL) native |= 32;
#endif
    if (flags & O_TRUNC) native |= 8;
    if (flags & O_APPEND) native |= 16;
    return (int)path_call(26, path, native);
}
ssize_t read(int fd, void *buffer, size_t size) {
    if (!buffer && size) return fail(EFAULT);
    if (size > __LONG_MAX__) return fail(EINVAL);
    return checked(call(27, (u64)fd, (u64)buffer, size, 0));
}
ssize_t write(int fd, const void *buffer, size_t size) {
    if (!buffer && size) return fail(EFAULT);
    if (size > __LONG_MAX__) return fail(EINVAL);
    return checked(call(28, (u64)fd, (u64)buffer, size, 0));
}
int close(int fd) { return (int)checked(call(29, (u64)fd, 0, 0, 0)); }
int ftruncate(int fd, off_t size) {
    if (size < 0) return (int)fail(EINVAL);
    return (int)checked(call(232, (u64)fd, (u64)size, 0, 0));
}
int fsync(int fd) { return (int)checked(call(233, (u64)fd, 0, 0, 0)); }
pid_t getpid(void) { return checked(call(234, 0, 0, 0, 0)); }
int dup2(int from, int to) {
    return (int)checked(call(30, (u64)from, (u64)to, 0, 0));
}
int pipe(int fds[2]) {
    if (!fds) return (int)fail(EFAULT);
    u64 native[2];
    if (checked(call(31, (u64)native, 0, 0, 0)) < 0) return -1;
    fds[0] = (int)native[0]; fds[1] = (int)native[1];
    return 0;
}
off_t lseek(int fd, off_t offset, int whence) {
    if (whence < SEEK_SET || whence > SEEK_END) return fail(EINVAL);
    return checked(call(33, (u64)fd, (u64)offset, (u64)whence, 0));
}
int chdir(const char *path) { return (int)path_call(146, path, 0); }
char *getcwd(char *buffer, size_t size) {
    if (!buffer) { fail(EFAULT); return NULL; }
    if (!size) { fail(EINVAL); return NULL; }
    long length = call(147, (u64)buffer, size - 1, 0, 0);
    if (length < 0) {
        fail(length == -4 ? ERANGE : native_error(length));
        return NULL;
    }
    buffer[length] = 0;
    return buffer;
}
int rename(const char *oldpath, const char *newpath) {
    long a = text_length(oldpath, MINIK_PATH_MAX, ENAMETOOLONG);
    if (a < 0) return -1;
    long b = text_length(newpath, MINIK_PATH_MAX, ENAMETOOLONG);
    if (b < 0) return -1;
    return (int)checked(call(145, (u64)oldpath, (u64)a, (u64)newpath, (u64)b));
}

struct native_stat { u64 node, size, kind; uid_t uid; gid_t gid; u64 mode; };
_Static_assert(sizeof(struct native_stat) == 40, "native FileStat layout");
_Static_assert(offsetof(struct native_stat, mode) == 32, "native FileStat mode");
static void convert_stat(struct stat *out, const struct native_stat *in) {
    out->st_ino = in->node; out->st_size = (off_t)in->size;
    out->st_uid = in->uid; out->st_gid = in->gid;
    out->st_mode = (mode_t)in->mode | (in->kind == 1 ? S_IFDIR : S_IFREG);
}
int stat(const char *path, struct stat *out) {
    if (!out) return (int)fail(EFAULT);
    struct native_stat native;
    if (path_call(130, path, (u64)&native) < 0) return -1;
    convert_stat(out, &native);
    return 0;
}
int fstat(int fd, struct stat *out) {
    if (!out) return (int)fail(EFAULT);
    struct native_stat native;
    if (checked(call(131, (u64)fd, (u64)&native, 0, 0)) < 0) return -1;
    convert_stat(out, &native);
    return 0;
}
int mkdir(const char *path, mode_t mode) {
    if (mode != 0755) return (int)fail(ENOTSUP);
    return (int)path_call(13, path, 0);
}
int chmod(const char *path, mode_t mode) {
    if (mode & ~0777u) return (int)fail(ENOTSUP);
    return (int)path_call(132, path, mode);
}
static int remove_kind(const char *path, int directory) {
    struct stat info;
    if (stat(path, &info) < 0) return -1;
    if (S_ISDIR(info.st_mode) != directory)
        return (int)fail(directory ? ENOTDIR : EISDIR);
    return (int)path_call(144, path, 0);
}
int unlink(const char *path) { return remove_kind(path, 0); }
int rmdir(const char *path) { return remove_kind(path, 1); }
int isatty(int fd) {
    long result = checked(call(34, (u64)fd, 0, 0, 0));
    if (result < 0) return 0;
    if (!result) { fail(ENOTTY); return 0; }
    return 1;
}

static pid_t spawn(const char *command, const int *stdio) {
    long length = text_length(command, MINIK_ARGS_MAX, E2BIG);
    if (length < 0) return -1;
    u64 native[3];
    if (stdio)
        for (size_t n = 0; n < 3; ++n) native[n] = (u64)stdio[n];
    return checked(call(stdio ? 32 : 4, (u64)command, (u64)length,
                        stdio ? (u64)native : 0, 0));
}
pid_t minik_spawn(const char *command) { return spawn(command, NULL); }
pid_t minik_spawn_io(const char *command, const int stdio[3]) {
    if (!stdio) return fail(EFAULT);
    return spawn(command, stdio);
}
int minik_cancel(pid_t pid) {
    if (pid <= 0) return (int)fail(EINVAL);
    return (int)checked(call(192, (u64)pid, 0, 0, 0));
}
int minik_yield(void) { return (int)checked(call(6, 0, 0, 0, 0)); }
int minik_terminal_get_mode(unsigned long *mode) {
    if (!mode) return (int)fail(EFAULT);
    return (int)checked(call(200, (u64)mode, 0, 0, 0));
}
int minik_terminal_set_mode(unsigned long mode) {
    return (int)checked(call(198, mode, 0, 0, 0));
}
ssize_t minik_terminal_read(int fd, void *buffer, size_t size, unsigned timeout) {
    if (!buffer && size) return fail(EFAULT);
    if (size > __LONG_MAX__) return fail(EINVAL);
    return checked(call(201, (u64)fd, (u64)buffer, size, timeout));
}
int minik_sleep_ms(unsigned ms) { return (int)checked(call(48, ms, 0, 0, 0)); }
pid_t waitpid(pid_t pid, int *status, int options) {
    if (pid <= 0 || (options & ~WNOHANG)) return fail(ENOTSUP);
    for (;;) {
        long native = 0;
        long result = call(196, (u64)pid, (u64)&native, 0, 0);
        if (result < 0) return fail(result == -9 ? ECHILD : native_error(result));
        if (result == 1) {
            /* Native cancellation/faults are exit codes, never POSIX signals. */
            if (status) *status = (int)(native & 255) << 8;
            return pid;
        }
        if (options & WNOHANG) return 0;
        if (minik_yield() < 0) return -1;
    }
}
pid_t fork(void) { return fail(ENOSYS); }
int execve(const char *path, char *const argv[], char *const envp[]) {
    (void)path; (void)argv; (void)envp;
    return (int)fail(ENOSYS);
}
_Noreturn void _exit(int status) {
    call(3, (u64)(unsigned char)status, 0, 0, 0);
    for (;;) __asm__ volatile("pause");
}
static void (*exit_functions[32])(void);
static size_t exit_count;
int atexit(void (*fn)(void)) {
    if (!fn) return (int)fail(EINVAL);
    if (exit_count == 32) return (int)fail(ENOMEM);
    exit_functions[exit_count++] = fn;
    return 0;
}
_Noreturn void exit(int status) {
    while (exit_count) exit_functions[--exit_count]();
    _exit(status);
}
_Noreturn void abort(void) { _exit(134); }

const char *strerror(int error) {
    switch (error) {
    case 0: return "No error";
    case ENOENT: return "No such file or directory";
    case EACCES: return "Permission denied";
    case EBADF: return "Bad file descriptor";
    case EINVAL: return "Invalid argument";
    case ENOTSUP: return "Operation not supported";
    case ENOSYS: return "Function not implemented";
    case ECHILD: return "No child process";
    case EIO: return "I/O error";
    case EPIPE: return "Broken pipe";
    case ENOSPC: return "No space left";
    case ENOMEM: return "Out of memory";
    case EROFS: return "Read-only filesystem";
    case EISDIR: return "Is a directory";
    case ENOTDIR: return "Not a directory";
    case EEXIST: return "File exists";
    case ERANGE: return "Buffer too small";
    case EDOM: return "Math domain error";
    case EOVERFLOW: return "Value overflow";
    case ETIMEDOUT: return "Operation timed out";
    case EBUSY: return "Resource busy";
    case EMFILE: return "Too many open files";
    case ENOTTY: return "Not a console";
    case ENOTEMPTY: return "Directory not empty";
    case EXDEV: return "Cross-device rename";
    case EDQUOT: return "Quota exceeded";
    case EFBIG: return "File too large";
    case EAGAIN: return "Would block";
    case EFAULT: return "Bad address";
    case ENAMETOOLONG: return "Path too long";
    case E2BIG: return "Command too long";
    case ESRCH: return "No process";
    case EINTR: return "Interrupted operation";
    case EDEADLK: return "Deadlock";
    default: return "Unknown error";
    }
}
static int write_all(int fd, const char *text) {
    size_t size = strlen(text);
    while (size) {
        ssize_t n = write(fd, text, size);
        if (n < 0) return -1;
        if (!n) return (int)fail(EIO);
        text += n; size -= (size_t)n;
    }
    return 0;
}
int puts(const char *text) {
    if (write_all(1, text) < 0 || write_all(1, "\n") < 0) return -1;
    return 0;
}
void perror(const char *label) {
    int saved = errno;
    if (label && *label) {
        if (write_all(2, label) < 0 || write_all(2, ": ") < 0) return;
    }
    if (write_all(2, strerror(saved)) < 0 || write_all(2, "\n") < 0) return;
    errno = saved;
}

extern int main(int argc, char **argv);
extern int minik_c_environment(void);
_Noreturn void minik_c_start_legacy(void) {
    char raw[MINIK_ARGS_MAX + 1];
    char *argv[MINIK_ARGC_MAX + 1];
    long length = checked(call(9, (u64)raw, MINIK_ARGS_MAX, 0, 0));
    if (length < 0) { perror("crt0 arguments"); _exit(126); }
    raw[length] = 0;
    int argc = 0;
    char *p = raw;
    /* ASCII whitespace only. Quotes/backslashes remain literal bytes. */
    while (*p) {
        while (*p == ' ' || (*p >= '\t' && *p <= '\r')) ++p;
        if (!*p) break;
        if (argc == MINIK_ARGC_MAX) {
            errno = E2BIG; perror("crt0 arguments"); _exit(126);
        }
        argv[argc++] = p;
        while (*p && !(*p == ' ' || (*p >= '\t' && *p <= '\r'))) ++p;
        if (*p) *p++ = 0;
    }
    argv[argc] = NULL;
    exit(main(argc, argv));
}
_Noreturn void minik_c_start(void) {
    struct { u64 count, used; char bytes[512]; } vector;
    char *argv[MINIK_ARGC_MAX + 1];
    long result = call(148, (u64)&vector, 0, 0, 0);
    if (result >= 0) {
        if (result != 0 || vector.count > MINIK_ARGC_MAX || vector.used > sizeof(vector.bytes))
            goto malformed;
        size_t offset = 0;
        for (size_t n = 0; n < vector.count; ++n) {
            size_t len = strnlen(vector.bytes + offset, vector.used - offset);
            if (len == vector.used - offset) goto malformed;
            argv[n] = vector.bytes + offset;
            offset += len + 1;
        }
        if (offset != vector.used) goto malformed;
        argv[vector.count] = NULL;
        if (minik_c_environment() < 0) { perror("crt0 environment"); _exit(126); }
        exit(main((int)vector.count, argv));
    }
    /* Immutable older kernels return INVALID for an unknown syscall. */
    if (result != -1 && result != -23) {
        checked(result); perror("crt0 arguments"); _exit(126);
    }
    minik_c_start_legacy();
malformed:
    errno = EIO; perror("crt0 argument vector"); _exit(126);
}
#endif
