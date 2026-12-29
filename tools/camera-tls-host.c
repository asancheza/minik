/* HOST integration only: real bridge + real mbedTLS + POSIX loopback TLS.
   Never linked into Minik; never touches a camera, VM, TCC or global trust. */
#include "mbedtls/ssl.h"
#include <arpa/inet.h>
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <signal.h>
#include <sys/socket.h>
#include <sys/time.h>
#include <time.h>
#include <unistd.h>

int minik_tls_open(uint64_t, const char *, uint32_t *, unsigned char *);
int minik_tls_open_with_ca(uint64_t, const char *, uint32_t *, unsigned char *,
                          const unsigned char *, size_t);
int minik_tls_write(const unsigned char *, size_t);
int minik_tls_read(unsigned char *, size_t);
void minik_tls_free(void);
static unsigned char arena[512 * 1024];

long minik_time(long *out) {
    long now = time(NULL);
    if (out) *out = now;
    return now;
}
long minik_tls_millis(void) {
    struct timespec value;
    if (clock_gettime(CLOCK_MONOTONIC, &value) != 0) abort();
    return value.tv_sec * 1000 + value.tv_nsec / 1000000;
}
int64_t mbedtls_ms_time(void) { return minik_tls_millis(); }
void minik_tls_abort(int code) { exit(code ? code : 1); }
int minik_tls_entropy(unsigned char *bytes, size_t length) {
    int fd = open("/dev/urandom", O_RDONLY);
    if (fd < 0) return -1;
    size_t used = 0;
    while (used < length) {
        ssize_t n = read(fd, bytes + used, length - used);
        if (n <= 0) { close(fd); return -1; }
        used += (size_t)n;
    }
    return close(fd);
}
long minik_tls_send(uint64_t handle, const unsigned char *bytes, size_t length) {
    ssize_t n;
    do { n = send((int)handle, bytes, length, 0); } while (n < 0 && errno == EINTR);
    return n;
}
long minik_tls_recv(uint64_t handle, unsigned char *bytes, size_t length) {
    ssize_t n;
    do { n = recv((int)handle, bytes, length, 0); } while (n < 0 && errno == EINTR);
    return n;
}
static void check(int condition, const char *description) {
    if (!condition) { fprintf(stderr, "FAIL HOST TLS: %s\n", description); exit(1); }
}
static int connect_local(unsigned port) {
    int fd = socket(AF_INET, SOCK_STREAM, 0);
    check(fd >= 0, "socket");
    struct timeval timeout = {3, 0};
    check(setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &timeout, sizeof(timeout)) == 0, "recv timeout");
    check(setsockopt(fd, SOL_SOCKET, SO_SNDTIMEO, &timeout, sizeof(timeout)) == 0, "send timeout");
    struct sockaddr_in peer = {0};
    peer.sin_family = AF_INET;
    peer.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    peer.sin_port = htons((uint16_t)port);
    check(connect(fd, (struct sockaddr *)&peer, sizeof(peer)) == 0, "loopback connect");
    return fd;
}
static size_t read_ca(const char *path, unsigned char bytes[8193]) {
    FILE *file = fopen(path, "rb");
    check(file != NULL, "open synthetic CA");
    size_t n = fread(bytes, 1, 8193, file);
    check(!ferror(file) && n > 0 && n <= 8192, "read synthetic CA bounds");
    check(fclose(file) == 0, "close synthetic CA");
    return n;
}
static void attempt(unsigned port, const unsigned char *ca, size_t length,
                    const char *name, int expected, int defaults) {
    int fd = connect_local(port);
    uint32_t flags = 0;
    int result = defaults ? minik_tls_open(fd, name, &flags, arena)
        : minik_tls_open_with_ca(fd, name, &flags, arena, ca, length);
    if ((result == 0) != expected) {
        fprintf(stderr, "TLS result=%d flags=0x%x expected=%d default=%d name=%s\n",
                result, flags, expected, defaults, name);
        exit(1);
    }
    if (expected) {
        check(flags == 0, "all certificate flags clear");
        /* Attempting another handle cannot replace the active connection/CA. */
        uint32_t second_flags = 0;
        check(minik_tls_open_with_ca(fd, "wrong.local", &second_flags, arena, ca, length) != 0,
              "active session is exclusive");
        check(minik_tls_write((const unsigned char *)"ping", 4) == 4, "authenticated write");
        unsigned char response[4];
        size_t used = 0;
        while (used < sizeof(response)) {
            int n = minik_tls_read(response + used, sizeof(response) - used);
            check(n > 0, "authenticated read");
            used += (size_t)n;
        }
        check(response[0]=='p' && response[1]=='o' && response[2]=='n' && response[3]=='g',
              "TLS echo after failed competing session");
    }
    minik_tls_free();
    check(close(fd) == 0, "close socket");
    for (size_t i = 0; i < sizeof(arena); i++) check(arena[i] == 0, "session arena erased");
}
int main(int argc, char **argv) {
    signal(SIGPIPE, SIG_IGN);
    check(argc == 4, "port scoped-ca default-ca arguments");
    unsigned port = (unsigned)strtoul(argv[1], NULL, 10);
    unsigned char ca[8193], other[8193];
    size_t length = read_ca(argv[2], ca);
    size_t other_length = read_ca(argv[3], other);
    attempt(port, ca, length, "minik-camera.local", 1, 0);
    attempt(port, other, other_length, "minik-camera.local", 0, 0);
    attempt(port, ca, length, "wrong.local", 0, 0);
    attempt(port, ca, length - 1, "minik-camera.local", 0, 0);
    ca[length] = 0;
    attempt(port, ca, length + 1, "minik-camera.local", 0, 0);
    attempt(port, ca, 0, "minik-camera.local", 0, 0);
    attempt(port, ca, 8193, "minik-camera.local", 0, 0);
    attempt(port, ca, length, "minik-camera.local", 0, 1);
    attempt(port, ca, length, "minik-default.local", 0, 0);
    attempt(port, other, other_length, "minik-default.local", 1, 1);
    attempt(port, ca, length, "minik-camera.local", 1, 0);
    puts("PASS HOST real mbedTLS: scoped CA, wrong CA/name, invalid bounds/DER, session isolation, default trust unchanged.");
    return 0;
}
