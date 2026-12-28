/* SPDX-License-Identifier: MIT */
#include <errno.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
#include "native.h"
#include "utf.h"

extern long minik_c_syscall(unsigned long, unsigned long, unsigned long,
                           unsigned long, unsigned long);
typedef struct { uint64_t count, used; char bytes[512]; } argument_vector;
typedef struct {
    uint64_t program, program_len, command, command_len, argv, stdio;
} spawn_request;
_Static_assert(sizeof(argument_vector) == 528, "native argument ABI");
_Static_assert(sizeof(spawn_request) == 48, "native spawn ABI");

static int utf8(const char *text, size_t length) {
    for (size_t offset = 0; offset < length;) {
        Rune rune;
        char encoded[UTFmax];
        int consumed = charntorune(&rune, text + offset, length - offset);
        int produced = runetochar(encoded, &rune);
        if (consumed <= 0 || produced != consumed ||
            memcmp(encoded, text + offset, consumed)) {
            errno = EINVAL;
            return -1;
        }
        offset += consumed;
    }
    return 0;
}

int basic_canexec(const char *path) {
    struct stat st;
    struct { uint32_t uid, gid; } identity;
    if (stat(path, &st) < 0) return -1;
    if (!S_ISREG(st.st_mode)) { errno = EACCES; return 0; }
    if (minik_c_syscall(128, (uintptr_t)&identity, 0, 0, 0) < 0) return -1;
    /* Same owner/primary-group DAC as kernel/access.rs; stat checks parents. */
    unsigned shift = identity.uid == st.st_uid ? 6 : identity.gid == st.st_gid ? 3 : 0;
    int allowed = identity.uid == 0 ? !!(st.st_mode & 0111) : !!((st.st_mode >> shift) & 1);
    if (!allowed) errno = EACCES;
    return allowed;
}

static int candidate(char *out, const char *directory, size_t length, const char *name) {
    size_t n = strlen(name);
    int slash = length && directory[length - 1] != '/';
    if (length + slash + n > 128) { errno = ENAMETOOLONG; return -1; }
    memcpy(out, directory, length);
    if (slash) out[length++] = '/';
    memcpy(out + length, name, n + 1);
    return 0;
}

pid_t basic_spawn(char *const args[]) {
    argument_vector vector = {0};
    char program[129];
    if (!args || !args[0] || !*args[0]) { errno = EINVAL; return -1; }
    for (size_t i = 0; args[i]; ++i) {
        size_t length = strlen(args[i]) + 1;
        if (vector.count == 128 || length > sizeof(vector.bytes) - vector.used) {
            errno = E2BIG; return -1;
        }
        if (utf8(args[i], length - 1) < 0) return -1;
        memcpy(vector.bytes + vector.used, args[i], length);
        vector.used += length;
        ++vector.count;
    }
    if (strchr(args[0], '/')) {
        if (candidate(program, "", 0, args[0]) < 0) return -1;
    } else {
        const char *path = getenv("PATH");
        if (!path) { errno = ENOENT; return -1; }
        int denied = 0;
        for (const char *p = path;;) {
            const char *end = strchr(p, ':');
            size_t length = end ? (size_t)(end - p) : strlen(p);
            if (candidate(program, p, length, args[0]) < 0) return -1;
            int check = basic_canexec(program);
            if (check == 1) break;
            if (errno == EACCES) denied = 1;
            else if (errno != ENOENT && errno != ENOTDIR) return -1;
            if (!end) { errno = denied ? EACCES : ENOENT; return -1; }
            p = end + 1;
        }
    }
    /* Raw legacy text is deliberately only argv0; decoded argv is authoritative. */
    spawn_request request = {
        (uintptr_t)program, strlen(program), (uintptr_t)args[0], strlen(args[0]),
        (uintptr_t)&vector, 0
    };
    return minik_c_syscall(152, (uintptr_t)&request, 0, 0, 0);
}

int basic_wait(pid_t pid) {
    int status;
    if (waitpid(pid, &status, 0) < 0) return -1;
    return WEXITSTATUS(status);
}

int basic_clearenv(void) {
    while (environ && *environ) {
        char name[33];
        const char *equal = strchr(*environ, '=');
        if (!equal || (size_t)(equal - *environ) > 32) { errno = EIO; return -1; }
        size_t length = equal - *environ;
        memcpy(name, *environ, length);
        name[length] = 0;
        if (unsetenv(name) < 0) return -1;
    }
    return 0;
}

size_t basic_date_format(char *out, size_t capacity, const char *fmt,
                         const struct tm *date, time_t seconds) {
    static const char *days[] = {"Sun","Mon","Tue","Wed","Thu","Fri","Sat"};
    static const char *months[] = {"Jan","Feb","Mar","Apr","May","Jun","Jul","Aug","Sep","Oct","Nov","Dec"};
    size_t used = 0;
    for (; *fmt; ++fmt) {
        char piece[64];
        int n = 1;
        piece[0] = *fmt;
        if (*fmt == '%') {
            switch (*++fmt) {
            case '%': piece[0] = '%'; break;
            case 'n': piece[0] = '\n'; break;
            case 't': piece[0] = '\t'; break;
            case 'a': n = snprintf(piece, sizeof(piece), "%s", days[date->tm_wday]); break;
            case 'b': case 'h': n = snprintf(piece, sizeof(piece), "%s", months[date->tm_mon]); break;
            case 'Y': n = snprintf(piece, sizeof(piece), "%04d", date->tm_year + 1900); break;
            case 'y': n = snprintf(piece, sizeof(piece), "%02d", (date->tm_year + 1900) % 100); break;
            case 'm': n = snprintf(piece, sizeof(piece), "%02d", date->tm_mon + 1); break;
            case 'd': n = snprintf(piece, sizeof(piece), "%02d", date->tm_mday); break;
            case 'e': n = snprintf(piece, sizeof(piece), "%2d", date->tm_mday); break;
            case 'H': n = snprintf(piece, sizeof(piece), "%02d", date->tm_hour); break;
            case 'M': n = snprintf(piece, sizeof(piece), "%02d", date->tm_min); break;
            case 'S': n = snprintf(piece, sizeof(piece), "%02d", date->tm_sec); break;
            case 'j': n = snprintf(piece, sizeof(piece), "%03d", date->tm_yday + 1); break;
            case 'w': n = snprintf(piece, sizeof(piece), "%d", date->tm_wday); break;
            case 'u': n = snprintf(piece, sizeof(piece), "%d", date->tm_wday ? date->tm_wday : 7); break;
            case 'z': n = snprintf(piece, sizeof(piece), "+0000"); break;
            case 'Z': n = snprintf(piece, sizeof(piece), "UTC"); break;
            case 's': n = snprintf(piece, sizeof(piece), "%ld", seconds); break;
            case 'F': n = snprintf(piece, sizeof(piece), "%04d-%02d-%02d",
                                  date->tm_year + 1900, date->tm_mon + 1, date->tm_mday); break;
            case 'T': n = snprintf(piece, sizeof(piece), "%02d:%02d:%02d",
                                  date->tm_hour, date->tm_min, date->tm_sec); break;
            default: errno = ENOTSUP; return 0;
            }
        }
        if (n < 0) return 0;
        if ((size_t)n >= sizeof(piece) || used >= capacity || (size_t)n >= capacity - used) {
            errno = E2BIG; return 0;
        }
        memcpy(out + used, piece, n);
        used += n;
    }
    if (!capacity) { errno = E2BIG; return 0; }
    out[used] = 0;
    return used;
}
