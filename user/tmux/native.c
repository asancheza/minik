/* SPDX-License-Identifier: MIT */
#include <errno.h>
#include <limits.h>
#include <minik-pty.h>
#include <poll.h>
#include <stdint.h>
#include <string.h>
#include <stdarg.h>
#include <sys/ioctl.h>
#include <sys/socket.h>
#include <termios.h>
#include <time.h>
#include <unistd.h>

extern long minik_c_syscall(unsigned long, unsigned long, unsigned long,
                           unsigned long, unsigned long);
_Static_assert(sizeof(struct minik_pty_pair) == 24, "native PtyPair");
_Static_assert(sizeof(struct minik_tty_mode) == 24, "native Termios");
_Static_assert(sizeof(struct minik_poll_fd) == 24, "native PollFd");
_Static_assert(sizeof(struct minik_pty_spawn) == 72, "native PtySpawn");
_Static_assert(sizeof(struct minik_local_peer) == 16, "native LocalPeer");
_Static_assert(sizeof(struct minik_local_message) == 56, "native LocalMessage");
_Static_assert(sizeof(struct minik_env_vector_ext) == 3088, "native extended environment");

static int fail(int error) { errno = error; return -1; }
static long path_call(unsigned long id, const char *path, unsigned long value) {
    if (!path) return fail(EFAULT);
    size_t length = strnlen(path, 129);
    if (!length || length > 128) return fail(length ? ENAMETOOLONG : EINVAL);
    return minik_c_syscall(id, (uintptr_t)path, length, value, 0);
}
int minik_pty_open(struct minik_pty_pair *pair) {
    if (!pair) return fail(EFAULT);
    return minik_c_syscall(273, (uintptr_t)pair, 0, 0, 0);
}
int minik_fd_nonblock(int fd, int enabled) {
    if (enabled != 0 && enabled != 1) return fail(EINVAL);
    return minik_c_syscall(280, fd, enabled, 1, 0) < 0 ? -1 : 0;
}
int minik_fd_is_nonblock(int fd) {
    return minik_c_syscall(280, fd, 0, 0, 0);
}
int minik_local_pair(int fds[2]) {
    uint64_t pair[2];
    if (!fds) return fail(EFAULT);
    long result = minik_c_syscall(287, (uintptr_t)pair, 0, 0, 0);
    if (result < 0) return -1;
    fds[0] = pair[0]; fds[1] = pair[1];
    return 0;
}
int dup(int fd) { return minik_c_syscall(294, fd, 0, 0, 0); }
int getdtablesize(void) { return 16; }
int getdtablecount(void) { return minik_c_syscall(295, 0, 0, 0, 0); }
static uint32_t identity(int group) {
    struct { uint32_t uid, gid; } value;
    if (minik_c_syscall(128, (uintptr_t)&value, 0, 0, 0) < 0) return UINT32_MAX;
    return group ? value.gid : value.uid;
}
uid_t getuid(void) { return identity(0); }
uid_t geteuid(void) { return identity(0); }
gid_t getgid(void) { return identity(1); }
gid_t getegid(void) { return identity(1); }
int getpeereid(int fd, uid_t *uid, gid_t *gid) {
    struct minik_local_peer peer;
    if (!uid || !gid) return fail(EFAULT);
    if (minik_local_peer(fd, &peer) < 0) return -1;
    *uid = peer.uid; *gid = peer.gid;
    return 0;
}
int minik_local_listen(const char *path, int backlog) {
    if (backlog < 1 || backlog > 8) return fail(EINVAL);
    return path_call(288, path, backlog);
}
int minik_local_connect(const char *path) { return path_call(289, path, 0); }
int minik_local_accept(int fd) { return minik_c_syscall(290, fd, 0, 0, 0); }
int shutdown(int fd, int how) {
    if (how != SHUT_RD && how != SHUT_WR && how != SHUT_RDWR) return fail(EINVAL);
    return minik_c_syscall(301, fd, how, 0, 0);
}
int minik_local_peer(int fd, struct minik_local_peer *peer) {
    if (!peer) return fail(EFAULT);
    return minik_c_syscall(293, fd, (uintptr_t)peer, 0, 0);
}
static ssize_t local_io(int fd, struct minik_local_message *message, unsigned long id) {
    if (!message || (!message->buffer && message->length)) return fail(EFAULT);
    if (message->length > 4096 || message->count > 4) return fail(E2BIG);
    return minik_c_syscall(id, fd, (uintptr_t)message, 0, 0);
}
ssize_t minik_local_send(int fd, struct minik_local_message *message) {
    return local_io(fd, message, 291);
}
ssize_t minik_local_recv(int fd, struct minik_local_message *message) {
    return local_io(fd, message, 292);
}

int poll(struct pollfd *fds, nfds_t count, int timeout) {
    struct minik_poll_fd native[16];
    if ((!fds && count) || count > 16) return fail(count > 16 ? E2BIG : EFAULT);
    if (timeout < -1) return fail(EINVAL);
    for (nfds_t i = 0; i < count; ++i) {
        if (fds[i].events & ~(POLLIN | POLLOUT)) return fail(ENOTSUP);
        native[i] = (struct minik_poll_fd){fds[i].fd, fds[i].events, 0};
        fds[i].revents = 0;
    }
    long result = minik_c_syscall(281, (uintptr_t)native, count, (long)timeout, 0);
    if (result < 0) {
        if (errno == EINTR && minik_signal_dispatch() < 0) return -1;
        return -1;
    }
    for (nfds_t i = 0; i < count; ++i) fds[i].revents = native[i].revents;
    return result;
}

int tcgetattr(int fd, struct termios *tio) {
    struct minik_tty_mode mode;
    if (!tio) return fail(EFAULT);
    if (minik_c_syscall(275, fd, (uintptr_t)&mode, 0, 0) < 0) return -1;
    if (mode.flags & ~63UL || mode.min > 1 || mode.time) return fail(EIO);
    memset(tio, 0, sizeof(*tio));
    if (mode.flags & 1) tio->c_lflag |= ICANON;
    if (mode.flags & 2) tio->c_lflag |= ECHO;
    if (mode.flags & 4) tio->c_lflag |= ISIG;
    if (mode.flags & 8) tio->c_iflag |= ICRNL;
    if (mode.flags & 16) tio->c_oflag |= OPOST;
    if (mode.flags & 32) tio->c_oflag |= ONLCR;
    tio->c_cflag = CS8 | CREAD;
    tio->c_cc[VINTR] = 3; tio->c_cc[VQUIT] = 28;
    tio->c_cc[VERASE] = 127; tio->c_cc[VKILL] = 21; tio->c_cc[VEOF] = 4;
    tio->c_cc[VMIN] = mode.min; tio->c_cc[VTIME] = mode.time;
    return 0;
}
int tcsetattr(int fd, int action, const struct termios *tio) {
    struct minik_tty_mode mode = {0};
    if (!tio) return fail(EFAULT);
    if (action != TCSANOW || (tio->c_iflag & ~ICRNL) ||
        (tio->c_oflag & ~(OPOST | ONLCR)) ||
        (tio->c_lflag & ~(ICANON | ECHO | ISIG)) ||
        tio->c_cflag != (CS8 | CREAD) || tio->c_cc[VMIN] > 1 ||
        tio->c_cc[VTIME]) return fail(ENOTSUP);
    cc_t expected[NCCS] = {0};
    expected[VINTR] = 3; expected[VQUIT] = 28;
    expected[VERASE] = 127; expected[VKILL] = 21; expected[VEOF] = 4;
    expected[VMIN] = tio->c_cc[VMIN];
    if (memcmp(expected, tio->c_cc, NCCS)) return fail(ENOTSUP);
    if (tio->c_lflag & ICANON) mode.flags |= 1;
    if (tio->c_lflag & ECHO) mode.flags |= 2;
    if (tio->c_lflag & ISIG) mode.flags |= 4;
    if (tio->c_iflag & ICRNL) mode.flags |= 8;
    if (tio->c_oflag & OPOST) mode.flags |= 16;
    if (tio->c_oflag & ONLCR) mode.flags |= 32;
    mode.min = tio->c_cc[VMIN];
    return minik_c_syscall(276, fd, (uintptr_t)&mode, 0, 0);
}
int tcflush(int fd, int action) {
    struct termios tio;
    if (action < TCIFLUSH || action > TCIOFLUSH) return fail(EINVAL);
    if (tcgetattr(fd, &tio) < 0) return -1;
    return fail(ENOTSUP);
}
int tcdrain(int fd) {
    struct termios tio;
    if (tcgetattr(fd, &tio) < 0) return -1;
    return fail(ENOTSUP);
}
int ioctl(int fd, unsigned long request, ...) {
    if (request != TIOCGWINSZ && request != TIOCSWINSZ && request != FIONBIO)
        return fail(ENOTSUP);
    va_list args;
    va_start(args, request);
    void *value = va_arg(args, void *);
    va_end(args);
    if (!value) return fail(EFAULT);
    if (request == TIOCGWINSZ || request == TIOCSWINSZ) {
        _Static_assert(sizeof(struct winsize) == 8, "native WinSize");
        return minik_c_syscall(request == TIOCGWINSZ ? 277 : 278, fd, (uintptr_t)value, 0, 0);
    }
    if (request == FIONBIO) return minik_fd_nonblock(fd, !!*(int *)value);
    return fail(ENOTSUP);
}
speed_t cfgetospeed(const struct termios *tio) {
    errno = tio ? ENOTSUP : EFAULT; return (speed_t)-1;
}
speed_t cfgetispeed(const struct termios *tio) { return cfgetospeed(tio); }
int cfsetospeed(struct termios *tio, speed_t speed) {
    (void)speed; return fail(tio ? ENOTSUP : EFAULT);
}
int cfsetispeed(struct termios *tio, speed_t speed) { return cfsetospeed(tio, speed); }
int clock_gettime(clockid_t id, struct timespec *value) {
    if (!value) return fail(EFAULT);
    if (id != CLOCK_MONOTONIC && id != CLOCK_REALTIME) return fail(ENOTSUP);
    long raw = minik_c_syscall(id == CLOCK_MONOTONIC ? 66 : 64, 0, 0, 0, 0);
    if (raw < 0) return -1;
    value->tv_sec = id == CLOCK_MONOTONIC ? raw / 1000 : raw;
    value->tv_nsec = id == CLOCK_MONOTONIC ? raw % 1000 * 1000000 : 0;
    return 0;
}
int clock_getres(clockid_t id, struct timespec *value) {
    if (id != CLOCK_MONOTONIC && id != CLOCK_REALTIME) return fail(ENOTSUP);
    if (value) *value = (struct timespec){id == CLOCK_REALTIME, id == CLOCK_MONOTONIC ? 1000000 : 0};
    return 0;
}

pid_t minik_pty_spawn(const char *program, char *const argv[], char *const env[],
                     const char *cwd, int slave) {
    struct minik_arg_vector args = {0};
    struct minik_env_vector_ext environment = {0};
    if (!program || !argv || !argv[0] || !env || !cwd) return fail(EFAULT);
    for (size_t i = 0; argv[i]; ++i) {
        size_t length = strnlen(argv[i], 512);
        if (i >= 128 || length >= sizeof(args.bytes) - args.used) return fail(E2BIG);
        memcpy(args.bytes + args.used, argv[i], length + 1);
        args.used += length + 1; ++args.count;
    }
    for (size_t i = 0; env[i]; ++i) {
        size_t length = strnlen(env[i], 162);
        const char *equal = memchr(env[i], '=', length);
        if (i >= 16 || !equal || equal == env[i] || equal - env[i] > 32 ||
            length - (equal - env[i]) - 1 > 128 ||
            length >= sizeof(environment.bytes) - environment.used) return fail(E2BIG);
        memcpy(environment.bytes + environment.used, env[i], length + 1);
        environment.used += length + 1; ++environment.count;
    }
    size_t length = strnlen(program, 129), cwd_length = strnlen(cwd, 129);
    if (!length || length > 128 || !cwd_length || cwd_length > 128) return fail(ENAMETOOLONG);
    struct minik_pty_spawn request = {
        (uintptr_t)program, length, (uintptr_t)program, length, (uintptr_t)&args,
        (uintptr_t)&environment, (uintptr_t)cwd, cwd_length, slave
    };
    long pid = minik_c_syscall(299, (uintptr_t)&request, 0, 0, 0);
    return pid == 0 ? fail(EIO) : pid;
}
