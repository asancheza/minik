/* SPDX-License-Identifier: MIT */
#include <errno.h>
#include <minik-pty.h>
#include <signal.h>
#include <stdint.h>
#include <string.h>
#include <unistd.h>

extern long minik_c_syscall(unsigned long, unsigned long, unsigned long,
                           unsigned long, unsigned long);
static struct sigaction actions[NSIG];
static unsigned long queued, ignored;
static const unsigned long supported = (1UL << SIGHUP) | (1UL << SIGINT) |
    (1UL << SIGQUIT) | (1UL << SIGTERM) | (1UL << SIGCHLD) | (1UL << SIGWINCH);
static int fail(int error) { errno = error; return -1; }
int sigaction(int sig, const struct sigaction *action, struct sigaction *old) {
    if (sig <= 0 || sig >= NSIG || sig == SIGKILL) return fail(EINVAL);
    if (!(supported & (1UL << sig))) return fail(ENOTSUP);
    struct sigaction previous = actions[sig];
    if (action) {
        struct sigaction next = *action;
        if (next.sa_flags || next.sa_mask) return fail(ENOTSUP);
        if (next.sa_handler == SIG_ERR) return fail(EINVAL);
        unsigned long q = queued & ~(1UL << sig), i = ignored & ~(1UL << sig);
        if (next.sa_handler == SIG_IGN) i |= 1UL << sig;
        else if (next.sa_handler != SIG_DFL) q |= 1UL << sig;
        if (minik_c_syscall(284, q, i, 0, 0) < 0) return -1;
        queued = q; ignored = i; actions[sig] = next;
    }
    if (old) *old = previous;
    return 0;
}
void (*signal(int sig, void (*handler)(int)))(int) {
    struct sigaction next = {.sa_handler = handler}, old;
    return sigaction(sig, &next, &old) < 0 ? SIG_ERR : old.sa_handler;
}
int minik_signal_dispatch(void) {
    int saved = errno;
    long pending = minik_c_syscall(285, 0, 0, 0, 0);
    if (pending < 0) return -1;
    if ((unsigned long)pending & ~queued) return fail(EIO);
    void (*deliver[NSIG])(int);
    for (int sig = 1; sig < NSIG; ++sig) deliver[sig] = actions[sig].sa_handler;
    for (int sig = 1; sig < NSIG; ++sig)
        if ((unsigned long)pending & (1UL << sig)) deliver[sig](sig);
    errno = saved;
    return 0;
}
int sigemptyset(sigset_t *set) {
    if (!set) return fail(EFAULT);
    *set = 0; return 0;
}
int sigfillset(sigset_t *set) {
    if (!set) return fail(EFAULT);
    *set = ((1UL << NSIG) - 1) & ~1UL; return 0;
}
int sigaddset(sigset_t *set, int sig) {
    if (!set) return fail(EFAULT);
    if (sig <= 0 || sig >= NSIG) return fail(EINVAL);
    *set |= 1UL << sig; return 0;
}
int sigdelset(sigset_t *set, int sig) {
    if (!set) return fail(EFAULT);
    if (sig <= 0 || sig >= NSIG) return fail(EINVAL);
    *set &= ~(1UL << sig); return 0;
}
int sigismember(const sigset_t *set, int sig) {
    if (!set) return fail(EFAULT);
    if (sig <= 0 || sig >= NSIG) return fail(EINVAL);
    return !!(*set & (1UL << sig));
}
int sigprocmask(int how, const sigset_t *set, sigset_t *old) {
    (void)how; (void)set; (void)old;
    return fail(ENOTSUP);
}
int kill(long pid, int sig) {
    if (sig < 0 || sig >= NSIG) return fail(EINVAL);
    if (sig && sig != SIGKILL && !(supported & (1UL << sig))) return fail(ENOTSUP);
    return minik_c_syscall(283, (unsigned long)pid, sig, 0, 0);
}
int killpg(pid_t group, int sig) {
    if (group < 0) return fail(EINVAL);
    return kill(-group, sig);
}
int raise(int sig) {
    if (kill(getpid(), sig) < 0) return -1;
    return minik_signal_dispatch();
}
pid_t setsid(void) { return minik_c_syscall(282, 0, 0, 0, 0); }
int setpgid(pid_t pid, pid_t group) {
    if (pid < 0 || group < 0) return fail(EINVAL);
    return minik_c_syscall(282, 2, pid, group, 0);
}
pid_t getppid(void) {
    struct minik_session_info info;
    if (minik_c_syscall(282, 1, 0, (uintptr_t)&info, 0) < 0) return -1;
    return info.parent;
}
pid_t tcgetpgrp(int fd) { return minik_c_syscall(279, fd, 1, 0, 0); }
int tcsetpgrp(int fd, pid_t group) {
    if (group <= 0) return fail(EINVAL);
    return minik_c_syscall(279, fd, 2, group, 0);
}
char *strsignal(int sig) {
    switch (sig) {
    case SIGHUP: return "Hangup";
    case SIGINT: return "Interrupt";
    case SIGQUIT: return "Quit";
    case SIGKILL: return "Killed";
    case SIGTERM: return "Terminated";
    case SIGCHLD: return "Child status changed";
    case SIGWINCH: return "Window size changed";
    default: errno = ENOTSUP; return "Unsupported native signal";
    }
}
