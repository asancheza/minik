/* SPDX-License-Identifier: MIT */
/* Host-only native-record fixtures; never linked into a guest executable. */
#include <assert.h>
#include <errno.h>
#include <minik-pty.h>
#include <poll.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/socket.h>
#include <termios.h>
#include <wchar.h>
#include <unistd.h>
#include <signal.h>
#include <fnmatch.h>
#include <time.h>
char *minik_utc_ctime_r(const time_t *, char *);
int errno;
static unsigned calls;
static int pending_right = 1;
static int interrupt_poll, pending_signal, delivered_signal;
static int nonblocking;
static void on_signal(int sig) { assert(sig == SIGCHLD); ++delivered_signal; }
ssize_t write(int fd, const void *bytes, size_t size) {
    assert(fd == 7 && size == 4 && !memcmp(bytes, "abcd", 4));
    return 3;
}
ssize_t read(int fd, void *bytes, size_t size) {
    assert(fd == 7 && size == 4);
    memcpy(bytes, "abc", 3);
    return 3;
}
int close(int fd) { assert(fd == 10); return 0; }
long minik_c_syscall(unsigned long id, unsigned long a, unsigned long b,
                     unsigned long c, unsigned long d) {
    ++calls;
    assert(!d);
    if (id == 280) {
        assert(c <= 1);
        if (a != 4) { errno = EBADF; return -1; }
        if (c) { assert(b <= 1); nonblocking = b; }
        return nonblocking;
    }
    if (id == 284) {
        assert(!c && !(a & b) && !((a | b) & ~(1UL << SIGCHLD)));
        return 0;
    }
    if (id == 285) {
        assert(!a && !b && !c);
        int pending = pending_signal;
        pending_signal = 0;
        return pending ? 1UL << SIGCHLD : 0;
    }
    if (id == 287) {
        assert(!b && !c);
        ((uint64_t *)a)[0] = 3; ((uint64_t *)a)[1] = 4;
        return 0;
    }
    if (id == 291) {
        struct minik_local_message *message = (void *)b;
        assert(a == 7 && !c && message->length == 6 && message->count == 1);
        assert(message->rights[0] == 9 && !memcmp((void *)message->buffer, "abcdef", 6));
        return 2;
    }
    if (id == 292) {
        struct minik_local_message *message = (void *)b;
        assert(a == 7 && !c && message->length == 4);
        if (pending_right && !message->count) { errno = EMFILE; return -1; }
        if (!pending_right) { message->count = 0; return 0; }
        memcpy((void *)message->buffer, "abc", 3);
        message->rights[0] = 10; message->count = 1;
        pending_right = 0;
        return 3;
    }
    if (id == 275) {
        assert(a == 4 && !c);
        *(struct minik_tty_mode *)b = (struct minik_tty_mode){63, 1, 0};
        return 0;
    }
    if (id == 276) {
        struct minik_tty_mode *mode = (void *)b;
        assert(a == 4 && !c && !mode->flags && mode->min == 1 && !mode->time);
        return 0;
    }
    if (id == 281) {
        struct minik_poll_fd *fds = (void *)a;
        assert(b == 2 && !c && fds[0].fd == 4 && fds[0].events == POLLIN);
        assert(fds[1].fd == 5 && fds[1].events == POLLOUT);
        if (interrupt_poll) {
            interrupt_poll = 0; pending_signal = 1; errno = EINTR; return -1;
        }
        fds[0].revents = POLLIN; fds[1].revents = POLLHUP;
        return 2;
    }
    if (id == 299) {
        struct minik_pty_spawn *request = (void *)a;
        struct minik_arg_vector *args = (void *)(uintptr_t)request->argv;
        struct minik_env_vector_ext *env = (void *)(uintptr_t)request->environment;
        assert(!b && !c && request->slave == 5);
        assert(request->program_len == 7 &&
               !memcmp((void *)(uintptr_t)request->program, "/bin/sh", 7));
        assert(args->count == 3 && args->used == 8);
        assert(!memcmp(args->bytes, "sh\0\0a b\0", 8));
        assert((env->count == 1 || env->count == 2) && !memcmp(env->bytes, "TERM=tmux", 10));
        if (env->count == 2)
            assert(!strcmp((char *)env->bytes + 10, "TERM_PROGRAM_VERSION=3.5a"));
        return 42;
    }
    if (id == 301) {
        assert(a == 7 && b <= 2 && !c);
        return 0;
    }
    assert(!"unexpected native-record fixture");
    return -1;
}
int main(void) {
    char date[26];
    time_t stamp = 0;
    assert(minik_utc_ctime_r(&stamp, date) == date &&
           !strcmp(date, "Thu Jan  1 00:00:00 1970\n"));
    stamp = 951868799;
    assert(minik_utc_ctime_r(&stamp, date) == date &&
           !strcmp(date, "Tue Feb 29 23:59:59 2000\n"));
    stamp = 253402300800;
    assert(!minik_utc_ctime_r(&stamp, date) && errno == ERANGE && !date[0]);
    stamp = -1;
    assert(!minik_utc_ctime_r(&stamp, date) && errno == ERANGE && !date[0]);
    assert(minik_fd_nonblock(4, 1) == 0 && minik_fd_is_nonblock(4) == 1);
    assert(minik_fd_nonblock(4, 0) == 0 && minik_fd_is_nonblock(4) == 0);
    assert(minik_fd_nonblock(9, 1) == -1 && errno == EBADF);
    assert(shutdown(7, SHUT_RD) == 0 && shutdown(7, SHUT_WR) == 0 &&
           shutdown(7, SHUT_RDWR) == 0);
    unsigned shutdown_calls = calls;
    assert(shutdown(7, 3) == -1 && errno == EINVAL && calls == shutdown_calls);
    struct termios tio;
    assert(tcgetattr(4, &tio) == 0);
    tio.c_iflag = tio.c_oflag = tio.c_lflag = 0;
    assert(tcsetattr(4, TCSANOW, &tio) == 0);
    unsigned before = calls;
    tio.c_cc[VERASE] = 8;
    assert(tcsetattr(4, TCSANOW, &tio) == -1 && errno == ENOTSUP && calls == before);
    struct pollfd fds[] = {{4, POLLIN, 0}, {5, POLLOUT, 0}};
    assert(poll(fds, 2, 0) == 2 && fds[0].revents == POLLIN && fds[1].revents == POLLHUP);
    char *args[] = {"sh", "", "a b", NULL}, *env[] = {"TERM=tmux", NULL};
    assert(minik_pty_spawn("/bin/sh", args, env, "/data", 5) == 42);
    char *extended_env[] = {"TERM=tmux", "TERM_PROGRAM_VERSION=3.5a", NULL};
    assert(minik_pty_spawn("/bin/sh", args, extended_env, "/data", 5) == 42);
    char *large[] = {"A=1", "B=1", "C=1", "D=1", "E=1", "F=1", "G=1", "H=1",
        "I=1", "J=1", "K=1", "L=1", "M=1", "N=1", "O=1", "P=1", "Q=1", NULL};
    before = calls;
    assert(minik_pty_spawn("/bin/sh", args, large, "/data", 5) == -1 &&
           errno == E2BIG && calls == before);

    union { struct cmsghdr alignment; unsigned char bytes[CMSG_SPACE(sizeof(int)) * 2]; } control;
    memset(&control, 0, sizeof(control));
    struct msghdr message = {.msg_control = control.bytes, .msg_controllen = sizeof(control)};
    struct cmsghdr *first = CMSG_FIRSTHDR(&message);
    first->cmsg_len = CMSG_LEN(sizeof(int));
    struct cmsghdr *second = CMSG_NXTHDR(&message, first);
    assert(second && (unsigned char *)second == control.bytes + CMSG_SPACE(sizeof(int)));
    second->cmsg_len = CMSG_LEN(sizeof(int));
    assert(!CMSG_NXTHDR(&message, second));
    first->cmsg_len = (size_t)-1;
    assert(!CMSG_NXTHDR(&message, first));
    int pair[2];
    assert(socketpair(AF_UNIX, SOCK_STREAM, 0, pair) == 0 && pair[0] == 3 && pair[1] == 4);
    struct iovec vectors[] = {{"abc", 3}, {"def", 3}};
    message.msg_iov = vectors; message.msg_iovlen = 2;
    message.msg_controllen = CMSG_SPACE(sizeof(int));
    first->cmsg_len = CMSG_LEN(sizeof(int));
    first->cmsg_level = SOL_SOCKET; first->cmsg_type = SCM_RIGHTS;
    int right = 9;
    memcpy(CMSG_DATA(first), &right, sizeof(right));
    assert(sendmsg(7, &message, 0) == 2 && right == 9);
    before = calls;
    first->cmsg_len = sizeof(control) + 1;
    assert(sendmsg(7, &message, 0) == -1 && errno == EINVAL && calls == before);
    char left[2] = {'.', '.'}, tail[2] = {'.', '.'};
    struct iovec receive_vectors[] = {{left, 2}, {tail, 2}};
    struct msghdr receive = {.msg_iov = receive_vectors, .msg_iovlen = 2, .msg_flags = MSG_CTRUNC};
    assert(recvmsg(7, &receive, 0) == -1 && errno == EMFILE && pending_right &&
           receive.msg_flags == MSG_CTRUNC && left[0] == '.');
    receive.msg_control = control.bytes; receive.msg_controllen = sizeof(control);
    assert(recvmsg(7, &receive, 0) == 3 && !pending_right && !memcmp(left, "ab", 2) &&
           tail[0] == 'c' && tail[1] == '.' && !receive.msg_flags);
    memcpy(&right, CMSG_DATA(CMSG_FIRSTHDR(&receive)), sizeof(right));
    assert(right == 10 && receive.msg_controllen == CMSG_LEN(sizeof(int)));
    assert(recvmsg(7, &receive, 0) == 0 && !receive.msg_controllen);
    struct iovec plain[] = {{"ab", 2}, {"cd", 2}};
    assert(writev(7, plain, 2) == 3);
    assert(readv(7, receive_vectors, 2) == 3 && !memcmp(left, "ab", 2) && tail[0] == 'c');
    struct sigaction action = {.sa_handler = on_signal};
    assert(sigaction(SIGCHLD, &action, NULL) == 0);
    interrupt_poll = 1;
    assert(poll(fds, 2, 0) == -1 && errno == EINTR && delivered_signal == 1);
    before = calls;
    action.sa_flags = SA_RESTART;
    assert(sigaction(SIGCHLD, &action, NULL) == -1 && errno == ENOTSUP && calls == before);
    assert(sigaction(SIGUSR1, NULL, NULL) == -1 && errno == ENOTSUP && calls == before);
    assert(fnmatch("a*[0-9]", "abcdef3", 0) == 0);
    assert(fnmatch("a*", "a/b", FNM_PATHNAME) == FNM_NOMATCH);
    assert(fnmatch("[[:alpha:]]*", "\xce\xa9 text", 0) == 0);
    assert(fnmatch("\xce\xa3", "\xcf\x83", FNM_CASEFOLD) == 0);

    wchar_t code;
    mbstate_t state = {0};
    assert(mbrtowc(&code, "\xf0\x9f", 2, &state) == (size_t)-2 && !mbsinit(&state));
    assert(mbrtowc(&code, "\x98\x80", 2, &state) == 2 && code == 0x1f600 && mbsinit(&state));
    assert(wcwidth(code) == 2 && wcwidth(0x301) == 0 && wcwidth(0x65e5) == 2);
    assert(mbrtowc(&code, "\xe0\x80", 2, &state) == (size_t)-1 && errno == EILSEQ);
    assert(mbrtowc(&code, "\xed\xa0\x80", 3, &state) == (size_t)-1);
    assert(mbrtowc(&code, "A", 1, &state) == 1 && code == 'A');
    char bytes[4];
    assert(wcrtomb(bytes, 0x1f600, &state) == 4 && !memcmp(bytes, "\xf0\x9f\x98\x80", 4));
    assert(wcwidth(0xd800) == -1 && wcwidth(0x110000) == -1);

    unsigned char r, g, b;
    assert(sscanf("a1b2c3", "%2hhx%2hhx%2hhx", &r, &g, &b) == 3 &&
           r == 0xa1 && g == 0xb2 && b == 0xc3);
    unsigned x, y, col, row;
    assert(sscanf("80x24,0,1", "%ux%u,%u,%u", &x, &y, &col, &row) == 4 &&
           x == 80 && y == 24 && !col && row == 1);
    double real;
    assert(sscanf("0.5/", "%lf/", &real) == 1 && real == 0.5);
    assert(sscanf("", "%u", &x) == EOF && sscanf("bad", "%u", &x) == 0);
    puts("PASS tmux port: native-record validation, UTF-8/width, UTC dates, actual tmux scan formats");
    return 0;
}
