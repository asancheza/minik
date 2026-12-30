#define _GNU_SOURCE
#include <signal.h>
#include <stddef.h>
#include <stdint.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/syscall.h>
#include <sys/uio.h>
#include <ucontext.h>
#include <unistd.h>

_Static_assert(offsetof(ucontext_t, uc_mcontext) == 40, "x86_64 mcontext");
_Static_assert(offsetof(ucontext_t, uc_sigmask) == 296, "x86_64 sigmask");
_Static_assert(offsetof(mcontext_t, fpregs) == 184, "x86_64 fpstate pointer");
_Static_assert(sizeof(mcontext_t) == 256, "x86_64 mcontext size");

static volatile sig_atomic_t calls, failure, edit_context, nested, depth;
static volatile sig_atomic_t order, bad_frame;
static volatile sig_atomic_t peer;
static volatile sig_atomic_t faults;
static volatile sig_atomic_t expected_signal = SIGSEGV, expected_code = SEGV_MAPERR;
static volatile uintptr_t expected_address;
static long self;

static long call(long nr, unsigned long a, unsigned long b, unsigned long c,
                 unsigned long d) {
    register unsigned long r10 __asm__("r10") = d;
    long result;
    __asm__ volatile("syscall" : "=a"(result) : "a"(nr), "D"(a), "S"(b),
                     "d"(c), "r"(r10) : "rcx", "r11", "memory");
    return result;
}

static void check(int condition, int code) {
    if (!condition) {
        static const char message[] = "linux signals: FAILED\n";
        call(SYS_write, 2, (unsigned long)message, sizeof(message) - 1, 0);
        call(SYS_exit_group, code, 0, 0, 0);
        for (;;) {}
    }
}

static void second(int signal) {
    if (signal != SIGUSR2 || order != 2) failure = 1;
    order = 3;
}

static void handler(int signal, siginfo_t *info, void *raw) {
    ucontext_t *context = raw;
    calls++;
    depth++;
    if (signal != SIGUSR1 || info->si_signo != signal || info->si_code != SI_USER ||
        (peer ? info->si_pid <= 0 || info->si_pid == self : info->si_pid != self) ||
        info->si_uid != getuid() || !context->uc_mcontext.fpregs)
        failure = 2;
    if (nested && depth == 1) {
        if (call(SYS_kill, self, SIGUSR1, 0, 0) != 0 || calls != 2) failure = 3;
    }
    if (order == 1) {
        if (call(SYS_kill, self, SIGUSR2, 0, 0) != 0 || order != 1) failure = 4;
        order = 2;
    }
    if (edit_context) {
        __asm__ volatile("fninit; pcmpeqb %%xmm15, %%xmm15" ::: "xmm15");
        context->uc_mcontext.gregs[REG_RAX] = 73;
        context->uc_mcontext.fpregs->mxcsr = 0x3f80;
    }
    if (bad_frame == 1) context->uc_mcontext.gregs[REG_CSGSFS] &= ~0xffffUL;
    if (bad_frame == 2) context->uc_mcontext.fpregs->mxcsr = UINT32_MAX;
    if (bad_frame == 3) context->uc_mcontext.fpregs = (void *)1;
    if (bad_frame == 4) context->uc_mcontext.gregs[REG_RIP] = UINT64_MAX;
    if (bad_frame == 5) context->uc_mcontext.gregs[REG_RSP] = UINT64_MAX;
    if (bad_frame == 6)
        context->uc_mcontext.gregs[REG_EFL] |= (3 << 12) | (1 << 14) | (1 << 17);
    if (bad_frame == 7) context->uc_mcontext.fpregs = NULL;
    depth--;
}

static int boundaries(void) {
    struct kernel_action { uint64_t handler, flags, restorer, mask; };
    struct kernel_action ignore = {1, 0, 0, 0}, queried = {0};
    uint64_t mask = 1UL << (SIGUSR1 - 1), original, current;
    check(call(SYS_rt_sigaction, 65, 0, 0, 8) == -22 &&
          call(SYS_rt_sigaction, SIGKILL, (unsigned long)&ignore, 0, 8) == -22 &&
          call(SYS_rt_sigaction, SIGUSR1, 0, 0, 7) == -22, 81);
    check(call(SYS_rt_sigaction, SIGUSR1, 1, 0, 8) == -14 &&
          call(SYS_rt_sigaction, SIGUSR1, 0, 1, 8) == -14, 82);
    check(call(SYS_rt_sigaction, SIGUSR1, (unsigned long)&ignore, 1, 8) == -14 &&
          call(SYS_rt_sigaction, SIGUSR1, 0, (unsigned long)&queried, 8) == 0 &&
          queried.handler == 1, 83);
    check(call(SYS_rt_sigprocmask, SIG_SETMASK, 0, (unsigned long)&original, 8) == 0 &&
          call(SYS_rt_sigprocmask, SIG_BLOCK, (unsigned long)&mask, 1, 8) == -14 &&
          call(SYS_rt_sigprocmask, SIG_SETMASK, 0, (unsigned long)&current, 8) == 0 &&
          (current & mask), 84);
    check(call(SYS_rt_sigprocmask, SIG_SETMASK, (unsigned long)&original, 0, 8) == 0 &&
          call(SYS_rt_sigprocmask, 99, (unsigned long)&mask, 0, 8) == -22 &&
          call(SYS_rt_sigprocmask, SIG_SETMASK, 1, 0, 8) == -14 &&
          call(SYS_rt_sigpending, 1, 8, 0, 0) == -14, 85);
    check(call(SYS_tkill, 0, 0, 0, 0) == -22 &&
          call(SYS_tkill, (unsigned long)-1, 0, 0, 0) == -22 &&
          call(SYS_tgkill, 0, self, 0, 0) == -22 &&
          call(SYS_tgkill, self, self + 1, 0, 0) == -3, 121);
    ignore.flags = SA_ONSTACK;
    check(call(SYS_rt_sigaction, SIGUSR1, (unsigned long)&ignore, 0, 8) == -38, 86);
    ignore.flags = 1ULL << 40;
    check(call(SYS_rt_sigaction, SIGUSR1, (unsigned long)&ignore, 0, 8) == -38, 113);
    ignore.flags = SA_RESTART;
    check(call(SYS_rt_sigaction, SIGUSR1, (unsigned long)&ignore, 0, 8) == -38 &&
          call(SYS_kill, self, SIGSTOP, 0, 0) == -38 &&
          call(SYS_rt_sigaction, 64, 0, 0, 8) == -38, 87);
    static const char message[] = "linux signals: pointers/errno/commit/unsupported OK\n";
    check(call(SYS_write, 1, (unsigned long)message, sizeof(message) - 1, 0) ==
          sizeof(message) - 1, 88);
    return 37;
}

static void fault_handler(int signal, siginfo_t *info, void *raw) {
    ucontext_t *context = raw;
    if (signal == SIGILL || signal == SIGFPE) {
        if (info->si_code != (signal == SIGILL ? ILL_ILLOPN : FPE_INTDIV) ||
            (uintptr_t)info->si_addr != (uintptr_t)context->uc_mcontext.gregs[REG_RIP])
            failure = 5;
        context->uc_mcontext.gregs[REG_RIP] += 2;
    } else {
        if (signal != expected_signal || info->si_code != expected_code ||
            (uintptr_t)info->si_addr != expected_address)
            failure = 6;
        context->uc_mcontext.gregs[REG_RIP] += 3;
    }
    faults++;
}

static void pipe_handler(int signal) {
    if (signal != SIGPIPE) failure = 7;
    calls++;
}

static int entropy(int minik) {
    unsigned char bytes[8195];
    static const unsigned sizes[] = {1, 7, 8, 31, 32, 255, 256, 257, 4096, 8193};
    for (unsigned index = 0; index < sizeof(sizes) / sizeof(sizes[0]); index++) {
        unsigned size = sizes[index];
        memset(bytes, 0xa5, sizeof(bytes));
        check(call(SYS_getrandom, (unsigned long)&bytes[1], size, 0, 0) == size, 122);
        check(bytes[0] == 0xa5, 123);
        for (unsigned tail = size + 1; tail < sizeof(bytes); tail++)
            check(bytes[tail] == 0xa5, 124);
    }
    check(call(SYS_getrandom, (unsigned long)bytes, 32, 1, 0) == 32 &&
          getentropy(bytes, 32) == 0, 125);
    check(call(SYS_getrandom, (unsigned long)bytes, 0, 0, 0) == 0 &&
          call(SYS_getrandom, UINT64_MAX, 0, 1, 0) == -14, 126);
    check(call(SYS_getrandom, 1, 32, 0, 0) == -14 &&
          call(SYS_getrandom, UINT64_MAX, 32, 0, 0) == -14 &&
          call(SYS_getrandom, 1, UINT64_MAX, 0, 0) == -14, 127);
    check(call(SYS_getrandom, (unsigned long)bytes, 0, 8, 0) == -22 &&
          call(SYS_getrandom, (unsigned long)bytes, 32, 6, 0) == -22 &&
          call(SYS_getrandom, (unsigned long)bytes, 7, 1UL << 32, 0) == 7, 128);
    unsigned char *pages = mmap(NULL, 8192, PROT_READ | PROT_WRITE,
                                MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    check(pages != MAP_FAILED && mprotect(pages + 4096, 4096, PROT_NONE) == 0, 129);
    if (minik) {
        check(call(SYS_getrandom, 0, 0, 0, 0) == 0 &&
              call(SYS_getrandom, 1, 0, 8, 0) == -22, 140);
        check(call(SYS_getrandom, (unsigned long)pages, 8192, 0, 0) == 4096, 130);
        check(call(SYS_getrandom, (unsigned long)bytes, 1, 2, 0) == -38 &&
              call(SYS_getrandom, (unsigned long)bytes, 1, 4, 0) == -38, 131);
    }
    check(call(SYS_getrandom, (unsigned long)(pages + 4096), 1, 0, 0) == -14 &&
          mprotect(pages, 4096, PROT_READ) == 0 &&
          call(SYS_getrandom, (unsigned long)pages, 32, 0, 0) == -14 &&
          munmap(pages, 8192) == 0, 132);
    static const char message[] = "linux entropy: counts/canaries/getentropy/flags/pointers OK\n";
    check(call(SYS_write, 1, (unsigned long)message, sizeof(message) - 1, 0) ==
          sizeof(message) - 1, 133);
    return 37;
}

static int entropy_wait(int interrupt) {
    const unsigned size = 1024 * 1024;
    void *bytes = mmap(NULL, size, PROT_READ | PROT_WRITE,
                       MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    check(bytes != MAP_FAILED, 134);
    if (interrupt) {
        struct sigaction action = {0};
        action.sa_sigaction = handler;
        action.sa_flags = SA_SIGINFO;
        peer = 1;
        check(sigemptyset(&action.sa_mask) == 0 &&
              sigaction(SIGUSR1, &action, NULL) == 0, 135);
    }
    static const char message[] = "linux entropy: large request ready\n";
    check(call(SYS_write, 2, (unsigned long)message, sizeof(message) - 1, 0) ==
          sizeof(message) - 1, 136);
    long count = call(SYS_getrandom, (unsigned long)bytes, size, 0, 0);
    check(interrupt && count > 0 && count < size && calls == 1 && !failure, 137);
    check(munmap(bytes, size) == 0, 138);
    static const char passed[] = "linux entropy: in-flight partial/handler/return OK\n";
    check(call(SYS_write, 2, (unsigned long)passed, sizeof(passed) - 1, 0) ==
          sizeof(passed) - 1, 139);
    return 37;
}

int main(int argc, char **argv) {
    self = getpid();
    if (argc > 1 && !strcmp(argv[1], "entropy")) return entropy(0);
    if (argc > 1 && !strcmp(argv[1], "entropy-minik")) return entropy(1);
    if (argc > 1 && !strcmp(argv[1], "entropy-interrupt")) return entropy_wait(1);
    if (argc > 1 && !strcmp(argv[1], "entropy-cancel")) return entropy_wait(0);
    if (argc > 1 && !strcmp(argv[1], "bounds")) return boundaries();
    if (argc == 3 && !strcmp(argv[1], "send")) {
        unsigned long target = 0;
        for (const char *p = argv[2]; *p; p++) {
            check(*p >= '0' && *p <= '9' && target <= 214748364UL, 89);
            target = target * 10 + *p - '0';
        }
        check(target && target <= 2147483647UL &&
              call(SYS_kill, target, SIGUSR1, 0, 0) == 0, 90);
        return 37;
    }
    if (argc > 1 && !strcmp(argv[1], "hold")) {
        uint64_t blocked = UINT64_MAX;
        check(call(SYS_rt_sigprocmask, SIG_SETMASK, (unsigned long)&blocked, 0, 8) == 0, 105);
        static const char message[] = "linux signals: holder ready\n";
        check(call(SYS_write, 2, (unsigned long)message, sizeof(message) - 1, 0) ==
              sizeof(message) - 1, 91);
        for (;;) __asm__ volatile("pause");
    }
    int reset_default = argc > 1 && !strcmp(argv[1], "reset-default");
    sigset_t set, old, queried;
    struct sigaction action = {0}, previous = {0};
    action.sa_sigaction = handler;
    action.sa_flags = SA_SIGINFO;
    check(sigemptyset(&action.sa_mask) == 0 &&
          sigaction(SIGUSR1, &action, &previous) == 0, 61);
    if (argc > 1 && (!strcmp(argv[1], "pipe") || !strcmp(argv[1], "pipe-default"))) {
        peer = 1;
        if (!strcmp(argv[1], "pipe")) {
            struct sigaction broken = {0};
            broken.sa_handler = pipe_handler;
            check(sigemptyset(&broken.sa_mask) == 0 &&
                  sigaction(SIGPIPE, &broken, NULL) == 0, 114);
        }
        unsigned word = 1;
        static const char message[] = "linux signals: pipe ready\n";
        check(call(SYS_write, 2, (unsigned long)message, sizeof(message) - 1, 0) ==
              sizeof(message) - 1, 115);
        check(call(SYS_futex, (unsigned long)&word, 0x80, 1, 0) == -4 &&
              calls == 1 && !failure, 116);
        calls = 0;
        char byte = 'x';
        struct iovec vector = {&byte, 1};
        check(call(SYS_write, 1, (unsigned long)&byte, 1, 0) == -32 &&
              calls == 1 && !failure, 117);
        check(call(SYS_writev, 1, (unsigned long)&vector, 1, 0) == -32 &&
              calls == 2 && !failure, 118);
        struct sigaction ignored = {0};
        ignored.sa_handler = SIG_IGN;
        check(sigemptyset(&ignored.sa_mask) == 0 &&
              sigaction(SIGPIPE, &ignored, NULL) == 0 &&
              call(SYS_write, 1, (unsigned long)&byte, 1, 0) == -32 &&
              calls == 2, 119);
        static const char passed[] = "linux signals: write/writev SIGPIPE/EPIPE/ignore OK\n";
        check(call(SYS_write, 2, (unsigned long)passed, sizeof(passed) - 1, 0) ==
              sizeof(passed) - 1, 120);
        return 37;
    }
    if (argc > 1 && !strcmp(argv[1], "read")) {
        peer = 1;
        char byte;
        static const char message[] = "linux signals: read ready\n";
        check(call(SYS_write, 2, (unsigned long)message, sizeof(message) - 1, 0) ==
              sizeof(message) - 1, 92);
        check(call(SYS_read, 0, (unsigned long)&byte, 1, 0) == -4 &&
              calls == 1 && !failure, 93);
        static const char passed[] = "linux signals: read EINTR/handler/return OK\n";
        check(call(SYS_write, 2, (unsigned long)passed, sizeof(passed) - 1, 0) ==
              sizeof(passed) - 1, 100);
        return 37;
    }
    if (argc > 1 && !strcmp(argv[1], "futex")) {
        peer = 1;
        unsigned word = 1;
        static const char message[] = "linux signals: futex ready\n";
        check(call(SYS_write, 2, (unsigned long)message, sizeof(message) - 1, 0) ==
              sizeof(message) - 1, 101);
        check(call(SYS_futex, (unsigned long)&word, 0x80, 1, 0) == -4 &&
              calls == 1 && !failure, 102);
        static const char passed[] = "linux signals: futex EINTR/handler/return OK\n";
        check(call(SYS_write, 2, (unsigned long)passed, sizeof(passed) - 1, 0) ==
              sizeof(passed) - 1, 103);
        return 37;
    }
    if (argc > 1 && !strcmp(argv[1], "fault")) {
        action.sa_sigaction = fault_handler;
        check(sigaction(SIGILL, &action, NULL) == 0 &&
              sigaction(SIGFPE, &action, NULL) == 0 &&
              sigaction(SIGSEGV, &action, NULL) == 0 &&
              sigaction(SIGBUS, &action, NULL) == 0, 94);
        __asm__ volatile("ud2");
        __asm__ volatile("xor %%eax, %%eax; xor %%edx, %%edx; xor %%ecx, %%ecx; div %%ecx"
                         ::: "rax", "rdx", "rcx", "cc", "memory");
        __asm__ volatile("xor %%rax, %%rax; mov (%%rax), %%rax" ::: "rax", "cc", "memory");
        void *page = mmap(NULL, 4096, PROT_NONE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
        check(page != MAP_FAILED, 106);
        expected_address = (uintptr_t)page;
        expected_code = SEGV_ACCERR;
        __asm__ volatile("mov (%%rbx), %%rax" :: "b"(page) : "rax", "memory");
        check(mprotect(page, 4096, PROT_READ) == 0, 107);
        check(*(volatile unsigned char *)page == 0, 108);
        __asm__ volatile("xor %%rax, %%rax; mov %%rax, (%%rbx)"
                         :: "b"(page) : "rax", "cc", "memory");
        check(munmap(page, 4096) == 0, 109);
        long fd = call(SYS_open, (unsigned long)"/data/signal-sample", 0, 0, 0);
        check(fd >= 0, 110);
        void *file = mmap(NULL, 8192, PROT_READ, MAP_PRIVATE, fd, 0);
        check(file != MAP_FAILED && ((volatile unsigned char *)file)[17] == 0, 111);
        expected_address = (uintptr_t)file + 4096;
        __asm__ volatile("xor %%rax, %%rax; mov %%rax, (%%rbx)"
                         :: "b"(expected_address) : "rax", "cc", "memory");
        expected_signal = SIGBUS;
        expected_code = BUS_ADRERR;
        __asm__ volatile("mov (%%rbx), %%rax" :: "b"(expected_address) : "rax", "memory");
        check(munmap(file, 8192) == 0 && call(SYS_close, fd, 0, 0, 0) == 0, 112);
        check(faults == 7 && !failure, 95);
        static const char message[] =
            "linux signals: SIGILL/SIGFPE/SIGSEGV/SIGBUS/info/context recovery OK\n";
        check(call(SYS_write, 1, (unsigned long)message, sizeof(message) - 1, 0) ==
              sizeof(message) - 1, 96);
        return 37;
    }
    check(sigemptyset(&set) == 0 && sigaddset(&set, SIGUSR1) == 0 &&
          sigaddset(&set, SIGKILL) == 0 && sigaddset(&set, SIGSTOP) == 0 &&
          sigprocmask(SIG_BLOCK, &set, &old) == 0 &&
          sigprocmask(SIG_SETMASK, NULL, &queried) == 0 &&
          sigismember(&queried, SIGUSR1) == 1 &&
          sigismember(&queried, SIGKILL) == 0 &&
          sigismember(&queried, SIGSTOP) == 0, 62);
    check(call(SYS_kill, self, SIGUSR1, 0, 0) == 0 && calls == 0, 63);
    check(sigpending(&queried) == 0 && sigismember(&queried, SIGUSR1) == 1, 97);
    check(sigprocmask(SIG_SETMASK, &old, NULL) == 0 && calls == 1 && !failure, 64);
    check(sigaction(SIGUSR1, NULL, &previous) == 0 &&
          previous.sa_sigaction == handler && (previous.sa_flags & SA_SIGINFO), 65);

    calls = 0;
    edit_context = 1;
    static const unsigned char expected_xmm[16] =
        {0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15};
    static const long double expected_x87 = 1.25L;
    unsigned char actual_xmm[16];
    long double actual_x87;
    unsigned short original_control = 0x0b7f, actual_control;
    __asm__ volatile("fldcw %0; fldt %1; movdqu %2, %%xmm15"
                     :: "m"(original_control), "m"(expected_x87), "m"(expected_xmm)
                     : "xmm15");
    long delivered = call(SYS_kill, self, SIGUSR1, 0, 0);
    __asm__ volatile("movdqu %%xmm15, %0; fnstcw %1; fstpt %2"
                     : "=m"(actual_xmm), "=m"(actual_control), "=m"(actual_x87));
    check(delivered == 73 && calls == 1 && !failure &&
          !memcmp(expected_xmm, actual_xmm, 16) &&
          !memcmp(&expected_x87, &actual_x87, 10) &&
          actual_control == original_control, 66);
    unsigned csr;
    __asm__ volatile("stmxcsr %0" : "=m"(csr));
    check(csr == 0x3f80, 67);
    csr = 0x1f80;
    __asm__ volatile("fninit; ldmxcsr %0" :: "m"(csr));
    edit_context = 0;

    nested = 1;
    calls = 0;
    action.sa_flags = SA_SIGINFO | SA_NODEFER;
    check(sigaction(SIGUSR1, &action, NULL) == 0 &&
          call(SYS_kill, self, SIGUSR1, 0, 0) == 0 &&
          calls == 2 && depth == 0 && !failure, 68);
    nested = 0;

    struct sigaction other = {0};
    other.sa_handler = second;
    check(sigemptyset(&other.sa_mask) == 0 &&
          sigaction(SIGUSR2, &other, NULL) == 0, 69);
    action.sa_flags = SA_SIGINFO;
    check(sigaddset(&action.sa_mask, SIGUSR2) == 0 &&
          sigaction(SIGUSR1, &action, NULL) == 0, 70);
    order = 1;
    check(call(SYS_kill, self, SIGUSR1, 0, 0) == 0 && order == 3 && !failure, 71);
    order = 0;

    if (argc > 1 && !reset_default) {
        if (!strcmp(argv[1], "bad-cs")) bad_frame = 1;
        else if (!strcmp(argv[1], "bad-mxcsr")) bad_frame = 2;
        else if (!strcmp(argv[1], "bad-fp")) bad_frame = 3;
        else if (!strcmp(argv[1], "bad-rip")) bad_frame = 4;
        else if (!strcmp(argv[1], "bad-rsp")) bad_frame = 5;
        else if (!strcmp(argv[1], "flags")) bad_frame = 6;
        else if (!strcmp(argv[1], "fp-clear")) bad_frame = 7;
        else check(0, 72);
        if (bad_frame == 7) {
            unsigned changed = 0x5f80;
            __asm__ volatile("ldmxcsr %0" :: "m"(changed));
        }
        call(SYS_kill, self, SIGUSR1, 0, 0);
        if (bad_frame == 6 || bad_frame == 7) {
            unsigned long flags;
            __asm__ volatile("pushfq; pop %0" : "=r"(flags));
            check(!(flags & ((3 << 12) | (1 << 14) | (1 << 17))), 98);
            if (bad_frame == 7) {
                unsigned restored;
                __asm__ volatile("stmxcsr %0" : "=m"(restored));
                check(restored == 0x1f80, 104);
            }
            static const char message[] = "linux signals: privileged flags/FPU clear OK\n";
            check(call(SYS_write, 1, (unsigned long)message, sizeof(message) - 1, 0) ==
                  sizeof(message) - 1, 99);
            return 37;
        }
        check(0, 73);
    }
    check(sigemptyset(&action.sa_mask) == 0, 74);
    action.sa_flags = SA_SIGINFO | SA_RESETHAND;
    check(sigaction(SIGUSR1, &action, NULL) == 0, 75);
    check(call(SYS_kill, self, SIGUSR1, 0, 0) == 0, 77);
    if (reset_default) {
        call(SYS_kill, self, SIGUSR1, 0, 0);
        check(0, 80);
    }
    check(sigaction(SIGUSR1, NULL, &previous) == 0, 78);
    check(previous.sa_handler == SIG_DFL, 79);
    static const char message[] =
        "linux signals: mask/pending/info/GPR/FPU/nested/action-mask/reset/return OK\n";
    check(call(SYS_write, 1, (unsigned long)message, sizeof(message) - 1, 0) ==
          sizeof(message) - 1, 76);
    return 37;
}
