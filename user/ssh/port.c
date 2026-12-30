#include "port.h"
#include "mbedtls/platform.h"
#include <stdarg.h>
#include <stdint.h>
#include <limits.h>
#include <ctype.h>

extern long minik_ssh_millis(void);
extern void minik_ssh_platform_abort(void);

typedef union {
    size_t length;
    unsigned char align[16];
} Header;

void *minik_ssh_malloc(size_t length) {
    if (length > SIZE_MAX - sizeof(Header))
        return NULL;
    Header *header = mbedtls_calloc(1, sizeof(Header) + length);
    if (!header)
        return NULL;
    header->length = length;
    return header + 1;
}

void minik_ssh_free(void *pointer) {
    if (pointer)
        mbedtls_free((Header *)pointer - 1);
}

void *minik_ssh_calloc(size_t count, size_t length) {
    if (length && count > SIZE_MAX / length)
        return NULL;
    return minik_ssh_malloc(count * length);
}

void *minik_ssh_realloc(void *pointer, size_t length) {
    if (!pointer)
        return minik_ssh_malloc(length);
    if (!length) {
        minik_ssh_free(pointer);
        return NULL;
    }
    void *result = minik_ssh_malloc(length);
    if (result) {
        size_t old_length = ((Header *)pointer - 1)->length;
        memcpy(result, pointer, old_length < length ? old_length : length);
        minik_ssh_free(pointer);
    }
    return result;
}

static int port_errno;
int *minik_ssh_errno_location(void) { return &port_errno; }

/* Libssh2 is always nonblocking and has explicit Minik transport callbacks.
   Fail closed if a future upstream change reaches a POSIX fallback. */
int minik_ssh_select(int n, fd_set *r, fd_set *w, fd_set *e, struct timeval *t) {
    (void)n; (void)r; (void)w; (void)e; (void)t;
    port_errno = ENOSYS;
    return -1;
}
ssize_t minik_ssh_send(int fd, const void *p, size_t n, int flags) {
    (void)fd; (void)p; (void)n; (void)flags;
    port_errno = ENOSYS;
    return -1;
}
ssize_t minik_ssh_recv(int fd, void *p, size_t n, int flags) {
    (void)fd; (void)p; (void)n; (void)flags;
    port_errno = ENOSYS;
    return -1;
}
time_t minik_ssh_time(time_t *out) {
    time_t value = minik_ssh_millis() / 1000;
    if (out) *out = value;
    return value;
}
int minik_ssh_gettimeofday(struct timeval *out, void *zone) {
    (void)zone;
    long ms = minik_ssh_millis();
    if (ms < 0) return -1;
    out->tv_sec = ms / 1000;
    out->tv_usec = ms % 1000 * 1000;
    return 0;
}
void minik_ssh_abort(int code) {
    (void)code;
    minik_ssh_platform_abort();
    for (;;) {}
}
size_t minik_ssh_strlen(const char *s) {
    size_t n = 0;
    while (s[n]) n++;
    return n;
}
int minik_ssh_strcmp(const char *a, const char *b) {
    while (*a && *a == *b) { a++; b++; }
    return (unsigned char)*a - (unsigned char)*b;
}
int minik_ssh_strncmp(const char *a, const char *b, size_t n) {
    while (n && *a && *a == *b) { a++; b++; n--; }
    return n ? (unsigned char)*a - (unsigned char)*b : 0;
}
char *minik_ssh_strchr(const char *s, int c) {
    do { if (*s == (char)c) return (char *)s; } while (*s++);
    return NULL;
}
char *minik_ssh_strstr(const char *s, const char *needle) {
    size_t n = minik_ssh_strlen(needle);
    do { if (!minik_ssh_strncmp(s, needle, n)) return (char *)s; } while (*s++);
    return NULL;
}
void *minik_ssh_memchr(const void *p, int c, size_t n) {
    const unsigned char *s = p;
    while (n--) { if (*s == (unsigned char)c) return (void *)s; s++; }
    return NULL;
}
long minik_ssh_strtol(const char *text, char **end, int base) {
    const char *original = text;
    while (isspace((unsigned char)*text)) text++;
    int negative = *text == '-';
    if (*text == '-' || *text == '+') text++;
    if ((base == 0 || base == 16) && text[0] == '0' &&
        (text[1] == 'x' || text[1] == 'X') && isxdigit((unsigned char)text[2])) {
        text += 2; base = 16;
    }
    if (!base) base = *text == '0' ? 8 : 10;
    if (base < 2 || base > 36) { if (end) *end = (char *)original; return 0; }
    unsigned long value = 0, limit = negative ? (unsigned long)LONG_MAX + 1 : LONG_MAX;
    int any = 0, overflow = 0;
    for (;;) {
        unsigned char c = (unsigned char)*text;
        int digit = isdigit(c) ? c - '0' : isalpha(c) ? tolower(c) - 'a' + 10 : 36;
        if (digit >= base) break;
        if (value > (limit - (unsigned)digit) / (unsigned)base) overflow = 1;
        else if (!overflow) value = value * (unsigned)base + (unsigned)digit;
        any = 1; text++;
    }
    if (end) *end = (char *)(any ? text : original);
    if (overflow) { port_errno = ERANGE; return negative ? LONG_MIN : LONG_MAX; }
    return negative ? (long)(0UL - value) : (long)value;
}

/* Integer/string formats used by this upstream configuration; no stdio,
   floating point, locale, heap allocation, or host libc. */
int minik_ssh_snprintf(char *out, size_t size, const char *format, ...) {
    va_list args;
    va_start(args, format);
    size_t used = 0;
#define PUT(c) do { char ch = (c); if (size && used < size - 1) out[used] = ch; used++; } while (0)
    while (*format) {
        if (*format != '%') { PUT(*format++); continue; }
        format++;
        char pad = ' ';
        if (*format == '0') { pad = '0'; format++; }
        unsigned width = 0;
        while (*format >= '0' && *format <= '9')
            width = width * 10 + (unsigned)(*format++ - '0');
        int long_arg = 0;
        while (*format == 'l' || *format == 'z') { long_arg = 1; format++; }
        char spec = *format++;
        if (spec == '%') { PUT('%'); continue; }
        if (spec == 's') {
            const char *s = va_arg(args, const char *);
            if (!s) s = "(null)";
            while (*s) PUT(*s++);
            continue;
        }
        if (spec == 'c') { char c = (char)va_arg(args, int); PUT(c); continue; }
        if (spec != 'd' && spec != 'i' && spec != 'u' && spec != 'x' && spec != 'X') {
            va_end(args);
            if (size) out[0] = 0;
            return -1;
        }
        unsigned long value;
        int negative = 0;
        if (spec == 'd' || spec == 'i') {
            long signed_value = long_arg ? va_arg(args, long) : va_arg(args, int);
            negative = signed_value < 0;
            value = negative ? 0UL - (unsigned long)signed_value : (unsigned long)signed_value;
        } else value = long_arg ? va_arg(args, unsigned long) : va_arg(args, unsigned);
        unsigned base = (spec == 'x' || spec == 'X') ? 16 : 10;
        const char *digits = spec == 'X' ? "0123456789ABCDEF" : "0123456789abcdef";
        char buffer[32];
        size_t count = 0;
        do { buffer[count++] = digits[value % base]; value /= base; } while (value);
        if (negative) PUT('-');
        while (width > count + (unsigned)negative) { PUT(pad); width--; }
        while (count) { PUT(buffer[count - 1]); count--; }
    }
    if (size) out[used < size ? used : size - 1] = 0;
    va_end(args);
    return (int)used;
#undef PUT
}
