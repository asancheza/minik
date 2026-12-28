/* SPDX-License-Identifier: MIT */
/* Host-only boundary for tests; never included in native builds.
 * Real host spawn/wait is used to test decoded vectors, not Minik processes. */
#define _DEFAULT_SOURCE
#include <errno.h>
#include <spawn.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <unistd.h>
extern int test_errno;
extern ssize_t __real_test_write(int, const void *, size_t);
extern int __real_test_close(int);
ssize_t __wrap_test_write(int fd, const void *data, size_t length) {
    if (fd == 1 && getenv("BASIC_ZERO_WRITE")) return 0;
    return __real_test_write(fd, data, length);
}
int __wrap_test_close(int fd) {
    int result = __real_test_close(fd);
    if (fd >= 3 && result == 0 && getenv("BASIC_CLOSE_ERROR")) {
        test_errno = EIO;
        return -1;
    }
    return result;
}
extern char **environ;
extern int test_minik_c_environment(void);
__attribute__((constructor)) static void initialise_environment(void) {
    if (test_minik_c_environment() < 0) _exit(120);
}
extern long basic_base_syscall(unsigned long, unsigned long, unsigned long,
                               unsigned long, unsigned long);
long minik_c_syscall(unsigned long number, unsigned long a, unsigned long b,
                     unsigned long c, unsigned long d) {
    if (number == 297) { test_errno = EINVAL; return -1; }
    if (number == 128) {
        struct { uint32_t uid, gid; } *identity = (void *)a;
        identity->uid = getuid(); identity->gid = getgid();
        return 0;
    }
    if (number == 152) {
        struct { uint64_t program, program_len, command, command_len, argv, stdio; } *r = (void *)a;
        struct { uint64_t count, used; char bytes[512]; } *v = (void *)(uintptr_t)r->argv;
        char *args[129], *p = v->bytes;
        if (v->count > 128 || v->used > 512 || !v->count || r->stdio) {
            test_errno = E2BIG; return -1;
        }
        for (size_t i = 0; i < v->count; ++i) {
            if (p >= v->bytes + v->used) { test_errno = EINVAL; return -1; }
            args[i] = p;
            size_t length = strnlen(p, v->bytes + v->used - p);
            if (length == (size_t)(v->bytes + v->used - p)) { test_errno = EINVAL; return -1; }
            p += length + 1;
        }
        if (p != v->bytes + v->used) { test_errno = EINVAL; return -1; }
        args[v->count] = NULL;
        pid_t pid;
        int error = posix_spawn(&pid, (char *)(uintptr_t)r->program, NULL, NULL, args, environ);
        if (error) { test_errno = error; return -1; }
        return pid;
    }
    return basic_base_syscall(number, a, b, c, d);
}
long test_waitpid(long pid, int *status, int options) {
    if (pid <= 0 || options) { test_errno = EINVAL; return -1; }
    pid_t result = waitpid(pid, status, options);
    if (result < 0) test_errno = errno;
    return result;
}
