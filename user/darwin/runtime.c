/* SPDX-License-Identifier: MIT */
#include <ctype.h>
#include <errno.h>
#include <fcntl.h>
#include <minik.h>
#include <stdarg.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

int errno;
int darwin_mb_cur_max = 1;
uintptr_t darwin_stack_guard;
char **environ;
static char **arguments;
static void (*exit_callbacks[32])(void);
static size_t exit_count;
extern void darwin_stdio_init(void);

static long call(unsigned number, long a, long b, long c, long d, long e, long f) {
    register long fourth __asm__("r10") = d;
    register long fifth __asm__("r8") = e;
    register long sixth __asm__("r9") = f;
    long result = 0x02000000L + number;
    unsigned char failed;
    __asm__ volatile("syscall; setc %1"
                     : "+a"(result), "=qm"(failed)
                     : "D"(a), "S"(b), "d"(c), "r"(fourth), "r"(fifth), "r"(sixth)
                     : "rcx", "r11", "memory", "cc");
    if (failed) { errno = (int)result; return -1; }
    return result;
}

_Noreturn void _exit(int status) {
    call(1, status, 0, 0, 0, 0, 0);
    __builtin_trap();
}

_Noreturn void exit(int status) {
    while (exit_count) exit_callbacks[--exit_count]();
    fflush(NULL);
    _exit(status);
}

int atexit(void (*callback)(void)) {
    if (!callback) { errno = EINVAL; return -1; }
    if (exit_count == sizeof(exit_callbacks) / sizeof(*exit_callbacks)) {
        errno = ENOMEM; return -1;
    }
    exit_callbacks[exit_count++] = callback;
    return 0;
}

int *darwin_error(void) { return &errno; }
ssize_t read(int fd, void *bytes, size_t size) {
    return call(3, fd, (long)bytes, size, 0, 0, 0);
}
ssize_t write(int fd, const void *bytes, size_t size) {
    return call(4, fd, (long)bytes, size, 0, 0, 0);
}
int close(int fd) { return call(6, fd, 0, 0, 0, 0, 0); }
int dup2(int from, int to) { return call(90, from, to, 0, 0, 0, 0); }
int darwin_dup(int fd) { return call(41, fd, 0, 0, 0, 0, 0); }
int chdir(const char *path) { return call(12, (long)path, 0, 0, 0, 0, 0); }
int unlink(const char *path) { return call(10, (long)path, 0, 0, 0, 0, 0); }
int chmod(const char *path, mode_t mode) { return call(15, (long)path, mode, 0, 0, 0, 0); }
int fsync(int fd) { return call(95, fd, 0, 0, 0, 0, 0); }
int ftruncate(int fd, off_t length) { return call(201, fd, length, 0, 0, 0, 0); }
off_t lseek(int fd, off_t offset, int whence) { return call(199, fd, offset, whence, 0, 0, 0); }
pid_t getpid(void) { return call(20, 0, 0, 0, 0, 0, 0); }
unsigned darwin_getuid(void) { return call(24, 0, 0, 0, 0, 0, 0); }
unsigned darwin_geteuid(void) { return call(25, 0, 0, 0, 0, 0, 0); }
unsigned darwin_getgid(void) { return call(47, 0, 0, 0, 0, 0, 0); }
unsigned darwin_getegid(void) { return call(43, 0, 0, 0, 0, 0, 0); }
int darwin_getppid(void) { return call(39, 0, 0, 0, 0, 0, 0); }
int getentropy(void *bytes, size_t size) { return call(500, (long)bytes, size, 0, 0, 0, 0); }
int darwin_access(const char *path, int mode) { return call(33, (long)path, mode, 0, 0, 0, 0); }
int darwin_gettimeofday(void *time, void *zone) { return call(116, (long)time, (long)zone, 0, 0, 0, 0); }
int darwin_getattrlist(const char *path, const void *attributes, void *output, size_t size, unsigned options) {
    return call(220, (long)path, (long)attributes, (long)output, size, options, 0);
}
int open(const char *path, int flags, ...) {
    mode_t mode = 0;
    if (flags & O_CREAT) {
        va_list args;
        va_start(args, flags); mode = va_arg(args, mode_t); va_end(args);
    }
    return call(5, (long)path, flags, mode, 0, 0, 0);
}
int darwin_fcntl(int fd, int command, ...) {
    long argument = 0;
    if (command == 2 || command == 4) {
        va_list args;
        va_start(args, command); argument = va_arg(args, int); va_end(args);
    }
    return call(92, fd, command, argument, 0, 0, 0);
}
int pipe(int fds[2]) {
    if (!fds) { errno = EFAULT; return -1; }
    long result = 0x0200002a, second;
    unsigned char failed;
    __asm__ volatile("syscall; setc %2"
                     : "+a"(result), "=d"(second), "=qm"(failed)
                     : : "rcx", "r11", "memory", "cc");
    if (failed) { errno = (int)result; return -1; }
    fds[0] = (int)result; fds[1] = (int)second;
    return 0;
}
void *darwin_mmap(void *address, size_t size, int protection, int flags, int fd, off_t offset) {
    return (void *)call(197, (long)address, size, protection, flags, fd, offset);
}
int darwin_munmap(void *address, size_t size) {
    return call(73, (long)address, size, 0, 0, 0, 0);
}
int darwin_mprotect(void *address, size_t size, int protection) {
    return call(74, (long)address, size, protection, 0, 0, 0);
}
void *minik_c_pages(size_t count) {
    if (!count || count > SIZE_MAX / 4096) { errno = ENOMEM; return NULL; }
    void *result = darwin_mmap(NULL, count * 4096, 3, 0x1002, -1, 0);
    return result == (void *)-1 ? NULL : result;
}
char *getcwd(char *buffer, size_t size) {
    const uint32_t attributes[6] = {5, 0x08000000, 0, 0, 0, 0};
    unsigned char result[MINIK_PATH_MAX + 13];
    if (buffer && !size) { errno = EINVAL; return NULL; }
    if (darwin_getattrlist(".", attributes, result, sizeof(result), 1) < 0) return NULL;
    uint32_t length;
    memcpy(&length, result + 8, sizeof(length));
    if (!length || length > MINIK_PATH_MAX + 1) { errno = EIO; return NULL; }
    if (!buffer) {
        if (!size) size = length;
        if (size < length) { errno = ERANGE; return NULL; }
        buffer = malloc(size);
        if (!buffer) return NULL;
    } else if (size < length) { errno = ERANGE; return NULL; }
    memcpy(buffer, result + 12, length);
    return buffer;
}
int darwin_stat(const char *path, void *output) {
    return call(338, (long)path, (long)output, 0, 0, 0, 0);
}
int darwin_fstat(int fd, void *output) {
    return call(339, fd, (long)output, 0, 0, 0, 0);
}
static void native_stat(struct stat *out, const unsigned char bytes[144]) {
    uint16_t mode;
    memcpy(&mode, bytes + 4, 2); out->st_mode = mode;
    memcpy(&out->st_ino, bytes + 8, 8);
    memcpy(&out->st_uid, bytes + 16, 4);
    memcpy(&out->st_gid, bytes + 20, 4);
    memcpy(&out->st_size, bytes + 96, 8);
}
int stat(const char *path, struct stat *out) {
    if (!out) { errno = EFAULT; return -1; }
    unsigned char bytes[144];
    if (darwin_stat(path, bytes) < 0) return -1;
    native_stat(out, bytes); return 0;
}
int fstat(int fd, struct stat *out) {
    if (!out) { errno = EFAULT; return -1; }
    unsigned char bytes[144];
    if (darwin_fstat(fd, bytes) < 0) return -1;
    native_stat(out, bytes); return 0;
}
long darwin_sysconf(int name) {
    if (name == 29) return 4096;
    errno = EINVAL; return -1;
}
char *getenv(const char *name) {
    if (!name || !*name || strchr(name, '=')) return NULL;
    size_t size = strlen(name);
    for (char **item = environ; item && *item; ++item)
        if (!strncmp(*item, name, size) && (*item)[size] == '=') return *item + size + 1;
    return NULL;
}
const char *strerror(int error) {
    switch (error) {
    case 0: return "Undefined error: 0";
    case EPERM: return "Operation not permitted";
    case ENOENT: return "No such file or directory";
    case ESRCH: return "No such process";
    case EINTR: return "Interrupted system call";
    case EIO: return "Input/output error";
    case E2BIG: return "Argument list too long";
    case EBADF: return "Bad file descriptor";
    case ECHILD: return "No child processes";
    case EDEADLK: return "Resource deadlock avoided";
    case ENOMEM: return "Cannot allocate memory";
    case EACCES: return "Permission denied";
    case EFAULT: return "Bad address";
    case EBUSY: return "Resource busy";
    case EEXIST: return "File exists";
    case EXDEV: return "Cross-device link";
    case ENOTDIR: return "Not a directory";
    case EISDIR: return "Is a directory";
    case EINVAL: return "Invalid argument";
    case EMFILE: return "Too many open files";
    case ENOTTY: return "Inappropriate ioctl for device";
    case EFBIG: return "File too large";
    case ENOSPC: return "No space left on device";
    case ESPIPE: return "Illegal seek";
    case EROFS: return "Read-only file system";
    case EPIPE: return "Broken pipe";
    case EDOM: return "Numerical argument out of domain";
    case ERANGE: return "Result too large";
    case EAGAIN: return "Resource temporarily unavailable";
    case ENOTSUP: return "Operation not supported";
    case ETIMEDOUT: return "Operation timed out";
    case ENAMETOOLONG: return "File name too long";
    case ENOTEMPTY: return "Directory not empty";
    case EDQUOT: return "Disc quota exceeded";
    case ENOSYS: return "Function not implemented";
    case EOVERFLOW: return "Value too large to be stored in data type";
    case EILSEQ: return "Illegal byte sequence";
    default: return "Unknown error";
    }
}
static void report(const char *format, va_list args, int with_error) {
    int saved = errno;
    const char *program = arguments && arguments[0] ? arguments[0] : "darwin";
    const char *slash = strrchr(program, '/');
    fprintf(stderr, "%s: ", slash ? slash + 1 : program);
    if (format) { vfprintf(stderr, format, args); if (with_error) fputs(": ", stderr); }
    if (with_error) fputs(strerror(saved), stderr);
    fputc('\n', stderr);
    errno = saved;
}
void darwin_warn(const char *format, ...) {
    va_list args; va_start(args, format); report(format, args, 1); va_end(args);
}
void darwin_warnx(const char *format, ...) {
    va_list args; va_start(args, format); report(format, args, 0); va_end(args);
}
void darwin_warnc(int error, const char *format, ...) {
    int saved = errno;
    errno = error;
    va_list args; va_start(args, format); report(format, args, 1); va_end(args);
    errno = saved;
}
_Noreturn void darwin_err(int status, const char *format, ...) {
    va_list args; va_start(args, format); report(format, args, 1); va_end(args); exit(status);
}
_Noreturn void darwin_errx(int status, const char *format, ...) {
    va_list args; va_start(args, format); report(format, args, 0); va_end(args); exit(status);
}
_Noreturn void darwin_stack_fail(void) {
    fputs("darwin: stack protector check failed\n", stderr); _exit(127);
}
void *darwin_malloc_type_malloc(size_t size, uint64_t type) {
    (void)type; return malloc(size);
}
void *darwin_malloc_type_realloc(void *pointer, size_t size, uint64_t type) {
    (void)type; return realloc(pointer, size);
}
void darwin_bzero(void *pointer, size_t size) { memset(pointer, 0, size); }
char *darwin_strcpy_chk(char *to, const char *from, size_t capacity) {
    size_t length = strlen(from);
    if (length >= capacity) {
        fputs("darwin: object bounds check failed\n", stderr);
        _exit(127);
    }
    return memcpy(to, from, length + 1);
}
char *darwin_strsep(char **text, const char *delimiters) {
    char *start = *text;
    if (!start) return NULL;
    size_t length = strcspn(start, delimiters);
    if (start[length]) {
        start[length] = 0;
        *text = start + length + 1;
    } else {
        *text = NULL;
    }
    return start;
}
int darwin_mbtowc(int *wide, const char *text, size_t size) {
    if (!text) return 0;
    if (!size || (unsigned char)*text > 127) { errno = EILSEQ; return -1; }
    if (wide) *wide = (unsigned char)*text;
    return *text ? 1 : 0;
}
size_t darwin_mbrtowc(int *wide, const char *text, size_t size, void *state) {
    (void)state;
    if (!text) return 0;
    if (!size) return (size_t)-2;
    return (size_t)darwin_mbtowc(wide, text, size);
}
size_t darwin_mbrlen(const char *text, size_t size, void *state) {
    return darwin_mbrtowc(NULL, text, size, state);
}
size_t darwin_mbsrtowcs(wchar_t *out, const char **source, size_t capacity, void *state) {
    if (!source || !*source) { errno = EFAULT; return (size_t)-1; }
    const char *cursor = *source;
    size_t length = 0;
    while (!out || length < capacity) {
        int wide;
        size_t used = darwin_mbrtowc(&wide, cursor, 1, state);
        if (used == (size_t)-1) {
            if (out) *source = cursor;
            return (size_t)-1;
        }
        if (!used) {
            if (out) { out[length] = 0; *source = NULL; }
            return length;
        }
        if (out) out[length] = (wchar_t)wide;
        ++length;
        cursor += used;
    }
    *source = cursor;
    return length;
}
size_t darwin_mbstowcs(wchar_t *out, const char *source, size_t capacity) {
    return darwin_mbsrtowcs(out, &source, capacity, NULL);
}
int darwin_wcscoll(const wchar_t *left, const wchar_t *right) {
    while (*left && *left == *right) { ++left; ++right; }
    return (*left > *right) - (*left < *right);
}
extern int darwin_putchar(int);
unsigned darwin_putwchar(int wide) {
    if (wide < 0 || wide > 127) { errno = EILSEQ; return (unsigned)-1; }
    return (unsigned)darwin_putchar(wide);
}

typedef struct { int count; void *ranges; } RuneRange;
typedef struct {
    char magic[8], encoding[32];
    int (*decode)(const char *, size_t, const char **);
    int (*encode)(int, char *, size_t, char **);
    int invalid;
    uint32_t types[256];
    int lower[256], upper[256];
    RuneRange extended[3];
    void *variable;
    int variable_size, class_count;
    void *classes;
} RuneLocale;
_Static_assert(offsetof(RuneLocale, types) == 60 && sizeof(RuneLocale) == 3208, "Darwin rune ABI");
RuneLocale darwin_default_runes;
RuneLocale *darwin_current_runes = &darwin_default_runes;
static int rune_decode(const char *text, size_t size, const char **end) {
    if (!size || (unsigned char)*text > 127) {
        if (end) *end = text;
        return 0xfffd;
    }
    if (end) *end = text + 1;
    return (unsigned char)*text;
}
static int rune_encode(int rune, char *out, size_t size, char **end) {
    if (rune < 0 || rune > 127) { if (end) *end = NULL; return 0; }
    if (!out || size < 1) { if (end) *end = NULL; return 1; }
    *out = (char)rune; if (end) *end = out + 1; return 1;
}
int darwin_maskrune(int rune, unsigned long mask) {
    return rune >= 0 && rune < 256 ? (int)(darwin_default_runes.types[rune] & mask) : 0;
}
static void initialize_runes(void) {
    RuneLocale *r = &darwin_default_runes;
    memcpy(r->magic, "RuneMagA", 8); memcpy(r->encoding, "NONE", 5);
    r->decode = rune_decode; r->encode = rune_encode; r->invalid = 0xfffd;
    for (int c = 0; c < 256; ++c) {
        uint32_t type = 0;
        if (isalpha(c)) type |= 0x100;
        if (iscntrl(c)) type |= 0x200;
        if (isdigit(c)) type |= 0x400;
        if (isgraph(c)) type |= 0x800;
        if (islower(c)) type |= 0x1000;
        if (ispunct(c)) type |= 0x2000;
        if (isspace(c)) type |= 0x4000;
        if (isupper(c)) type |= 0x8000;
        if (isxdigit(c)) type |= 0x10000 | (isdigit(c) ? c - '0' : tolower(c) - 'a' + 10);
        if (c == ' ' || c == '\t') type |= 0x20000;
        if (isprint(c)) type |= 0x40000 | 0x40000000;
        r->types[c] = type; r->lower[c] = tolower(c); r->upper[c] = toupper(c);
    }
}
int darwin_socket(int domain, int type, int protocol) {
    (void)domain; (void)type; (void)protocol; errno = ENOTSUP; return -1;
}
int darwin_connect(int fd, const void *address, unsigned size) {
    (void)fd; (void)address; (void)size; errno = ENOTSUP; return -1;
}
int darwin_shutdown(int fd, int how) {
    (void)fd; (void)how; errno = ENOTSUP; return -1;
}
int darwin_getaddrinfo(const char *node, const char *service, const void *hints, void **result) {
    (void)node; (void)service; (void)hints;
    if (result) *result = NULL;
    errno = ENOTSUP; return 11;
}
void darwin_freeaddrinfo(void *result) {
    if (result) { fputs("darwin: unsupported resolver result\n", stderr); _exit(126); }
}
const char *darwin_gai_strerror(int error) {
    return error == 11 ? "System error" : "Unknown address resolution error";
}
void minik_darwin_init(int argc, char **argv, char **envp) {
    (void)argc; arguments = argv; environ = envp;
    darwin_stdio_init(); initialize_runes();
    for (unsigned attempt = 0; attempt < 4; ++attempt) {
        if (getentropy(&darwin_stack_guard, sizeof(darwin_stack_guard)) < 0)
            darwin_err(127, "stack protector entropy");
        if (darwin_stack_guard) return;
    }
    fputs("darwin: stack protector entropy is zero\n", stderr); _exit(127);
}
