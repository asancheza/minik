/* SPDX-License-Identifier: MIT */
#include <errno.h>
#include <fcntl.h>
#include <glob.h>
#include <minik-pty.h>
#include <pwd.h>
#include <regex.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/socket.h>
#include <sys/time.h>
#include <sys/utsname.h>
#include <time.h>
#include <unistd.h>

extern long minik_c_syscall(unsigned long, unsigned long, unsigned long,
                           unsigned long, unsigned long);
static int unsupported(void) { errno = ENOTSUP; return -1; }
int minik_utc_snapshot(struct timeval *out, void *zone) {
    if (!out) { errno = EFAULT; return -1; }
    if (zone) return unsupported();
    long seconds = minik_c_syscall(64, 0, 0, 0, 0);
    if (seconds < 0) return -1;
    out->tv_sec = seconds; out->tv_usec = 0;
    return 0;
}
char *minik_utc_ctime_r(const time_t *seconds, char *out) {
    static const char *const weekdays[] = {"Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"};
    static const char *const months[] = {"Jan", "Feb", "Mar", "Apr", "May", "Jun",
                                        "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"};
    struct tm value;
    if (!out || !seconds) { errno = EFAULT; return NULL; }
    out[0] = '\0';
    if (!gmtime_r(seconds, &value)) return NULL;
    if (value.tm_year > 8099) { errno = ERANGE; return NULL; }
    int length = snprintf(out, 26, "%s %s %2d %02d:%02d:%02d %04d\n",
                          weekdays[value.tm_wday], months[value.tm_mon], value.tm_mday,
                          value.tm_hour, value.tm_min, value.tm_sec, value.tm_year + 1900);
    if (length != 25) {
        out[0] = '\0';
        if (length >= 0) errno = ERANGE;
        return NULL;
    }
    return out;
}
char *minik_utc_ctime(const time_t *seconds) {
    static char out[26];
    return minik_utc_ctime_r(seconds, out);
}
int minik_tmux_access(const char *path, int mode) {
    if (mode & ~(R_OK | W_OK | X_OK) || mode & X_OK) return unsupported();
    if (!mode) { struct stat info; return stat(path, &info); }
    int flags = mode == R_OK ? O_RDONLY : mode == W_OK ? O_WRONLY : O_RDWR;
    int fd = open(path, flags);
    return fd < 0 ? -1 : close(fd);
}
/* Native file/directory nodes cannot be symbolic links. */
int lstat(const char *path, struct stat *out) { return stat(path, out); }
int minik_tmux_isatty(int fd) {
    struct minik_tty_mode mode;
    return minik_c_syscall(275, fd, (uintptr_t)&mode, 0, 0) < 0 ? 0 : 1;
}
int getpagesize(void) { return 4096; }
long sysconf(int name) {
    if (name == _SC_OPEN_MAX) return 16;
    if (name == _SC_PAGESIZE) return 4096;
    return unsupported();
}
int usleep(unsigned int usec) {
    return minik_c_syscall(48, ((unsigned long)usec + 999) / 1000, 0, 0, 0);
}
int fseeko(FILE *file, off_t offset, int whence) { return fseek(file, offset, whence); }
off_t ftello(FILE *file) { return ftell(file); }
int isascii(int c) { return (unsigned)c <= 127; }
uint16_t htons(uint16_t value) { return __builtin_bswap16(value); }
uint16_t ntohs(uint16_t value) { return htons(value); }
uint32_t htonl(uint32_t value) { return __builtin_bswap32(value); }
uint32_t ntohl(uint32_t value) { return htonl(value); }

int execvp(const char *path, char *const argv[]) { (void)path; (void)argv; return unsupported(); }
int execl(const char *path, const char *arg, ...) { (void)path; (void)arg; return unsupported(); }
int system(const char *command) { (void)command; return unsupported(); }
int getpeername(int fd, struct sockaddr *address, socklen_t *length) {
    (void)fd; (void)address; (void)length; return unsupported();
}
int getsockopt(int fd, int level, int option, void *value, socklen_t *length) {
    (void)fd; (void)level; (void)option; (void)value; (void)length;
    return unsupported();
}
char *ttyname(int fd) { (void)fd; unsupported(); return NULL; }
struct passwd *getpwuid(uid_t uid) { (void)uid; unsupported(); return NULL; }
struct passwd *getpwnam(const char *name) { (void)name; unsupported(); return NULL; }
int gethostname(char *out, size_t size) {
    if (!out || !size) { errno = EINVAL; return -1; }
    *out = 0; return unsupported();
}
int uname(struct utsname *out) {
    if (!out) { errno = EFAULT; return -1; }
    memset(out, 0, sizeof(*out)); return unsupported();
}
int regcomp(regex_t *out, const char *pattern, int flags) {
    (void)pattern; (void)flags;
    if (out) { out->re_nsub = 0; out->implementation = NULL; }
    unsupported(); return REG_ENOSYS;
}
int regexec(const regex_t *regex, const char *text, size_t count, regmatch_t matches[], int flags) {
    (void)regex; (void)text; (void)count; (void)matches; (void)flags;
    unsupported(); return REG_ENOSYS;
}
void regfree(regex_t *regex) { (void)regex; }
size_t regerror(int code, const regex_t *regex, char *out, size_t size) {
    (void)code; (void)regex;
    const char *text = "regular expressions are not supported by this native port";
    size_t needed = strlen(text) + 1;
    if (out && size) {
        size_t copied = needed < size ? needed : size;
        memcpy(out, text, copied - 1); out[copied - 1] = 0;
    }
    return needed;
}
int glob(const char *pattern, int flags, int (*error)(const char *, int), glob_t *out) {
    (void)pattern; (void)error;
    if (out && !(flags & GLOB_APPEND)) { out->gl_pathc = 0; out->gl_pathv = NULL; }
    unsupported(); return GLOB_ABORTED;
}
void globfree(glob_t *out) {
    if (!out) return;
    for (size_t i = 0; i < out->gl_pathc; ++i) free(out->gl_pathv[out->gl_offs + i]);
    free(out->gl_pathv); out->gl_pathv = NULL; out->gl_pathc = 0;
}
