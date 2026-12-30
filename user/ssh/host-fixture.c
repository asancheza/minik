/* Host interoperability fixture. Only the transport/entropy/output callbacks
   are hosted; exactly the production freestanding SSH archive is linked. */
#define _DEFAULT_SOURCE
#include <arpa/inet.h>
#include <errno.h>
#include <execinfo.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/random.h>
#include <sys/socket.h>
#include <time.h>
#include <unistd.h>

int minik_ssh_open(uint64_t, unsigned char *, size_t, const unsigned char *);
int minik_ssh_exec(const char *, size_t, const char *, size_t, const char *, size_t);
void minik_ssh_destroy(void);
const char *minik_ssh_last_error(void);
static unsigned char arena[768 * 1024];

long minik_ssh_millis(void) {
    struct timespec ts;
    if (clock_gettime(CLOCK_MONOTONIC, &ts)) return -1;
    return ts.tv_sec * 1000 + ts.tv_nsec / 1000000;
}
void minik_ssh_yield(void) { struct timespec ts = {0, 1000000}; nanosleep(&ts, NULL); }
void minik_ssh_platform_abort(void) {
    void *stack[32];
    int count = backtrace(stack, 32);
    backtrace_symbols_fd(stack, count, 2);
    _Exit(255);
}
int minik_ssh_entropy(unsigned char *out, size_t length) {
    while (length) {
        ssize_t count = getrandom(out, length, 0);
        if (count < 0 && errno == EINTR) continue;
        if (count <= 0) return -1;
        out += count;
        length -= (size_t)count;
    }
    return 0;
}
long minik_ssh_io(uint64_t fd, unsigned char *data, size_t length, int sending) {
    ssize_t count = sending ? send((int)fd, data, length, MSG_DONTWAIT | MSG_NOSIGNAL)
                            : recv((int)fd, data, length, MSG_DONTWAIT);
    if (count >= 0) return count;
    return errno == EAGAIN || errno == EWOULDBLOCK || errno == EINTR ? -11 : -5;
}
int minik_ssh_output(int stream, const unsigned char *data, size_t length) {
    FILE *out = stream ? stderr : stdout;
    return fwrite(data, 1, length, out) == length ? 0 : -1;
}
int main(int argc, char **argv) {
    if (argc != 6 || strlen(argv[4]) != 64) return 2;
    unsigned char pin[32];
    for (size_t i = 0; i < 32; i++) {
        char pair[3] = {argv[4][2*i], argv[4][2*i+1], 0};
        pin[i] = (unsigned char)strtoul(pair, NULL, 16);
    }
    int fd = socket(AF_INET, SOCK_STREAM, 0);
    struct sockaddr_in peer = {.sin_family = AF_INET, .sin_port = htons((uint16_t)atoi(argv[1])),
                               .sin_addr.s_addr = htonl(INADDR_LOOPBACK)};
    if (fd < 0 || connect(fd, (struct sockaddr *)&peer, sizeof(peer))) return 3;
    int code = minik_ssh_open((uint64_t)fd, arena, sizeof(arena), pin);
    if (!code) code = minik_ssh_exec(argv[2], strlen(argv[2]), argv[3], strlen(argv[3]),
                                     argv[5], strlen(argv[5]));
    if (code < 0) fprintf(stderr, "%s\n", minik_ssh_last_error());
    minik_ssh_destroy();
    close(fd);
    fprintf(stderr, "\nSSH_FIXTURE_RESULT=%d\n", code);
    return code < 0 ? 255 : code;
}
