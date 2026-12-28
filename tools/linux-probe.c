/* A Linux executable: no Minik headers, linker script, libc or ABI wrapper. */
typedef unsigned long u64;
static char bss[32];
static char stream[12289];
static long call(long nr, u64 a, u64 b, u64 c) {
    long result;
    __asm__ volatile("syscall" : "=a"(result) : "a"(nr), "D"(a), "S"(b), "d"(c)
                     : "rcx", "r11", "memory");
    return result;
}
static u64 length(const char *s) {
    u64 n = 0;
    while (s[n]) ++n;
    return n;
}
static int equal(const char *a, const char *b) {
    while (*a && *a == *b) { ++a; ++b; }
    return *a == *b;
}
static void output(const char *s) {
    u64 n = length(s);
    while (n) {
        long done = call(1, 1, (u64)s, n);
        if (done <= 0) {
            call(60, 90, 0, 0);
            for (;;) {}
        }
        s += done;
        n -= done;
    }
}
static void number(u64 value) {
    char bytes[24];
    unsigned n = 0;
    do { bytes[n++] = '0' + value % 10; value /= 10; } while (value);
    while (n) {
        char digit[2] = { bytes[--n], 0 };
        output(digit);
    }
}
__attribute__((noreturn)) void linux_main(u64 *stack) {
    u64 argc = stack[0];
    char **argv = (char **)(stack + 1);
    char **env = argv + argc + 1;
    if (argc == 2 && equal(argv[1], "stream")) {
        for (unsigned i = 0; i < sizeof(stream) - 1; ++i) stream[i] = 'x';
        output(stream);
        call(60, 0, 0, 0);
        for (;;) {}
    }
    if (argc == 2 && equal(argv[1], "bad-stack")) {
        output("linux: bad stack ready\n");
        __asm__ volatile("mov $-1, %%rsp; syscall" :: "a"(999) : "rcx", "r11", "memory");
        for (;;) {}
    }
    if (argc == 2 && equal(argv[1], "identity")) {
        output("linux: uid=");
        number(call(102, 0, 0, 0));
        output(" gid=");
        number(call(104, 0, 0, 0));
        output("\n");
        call(60, 0, 0, 0);
        for (;;) {}
    }
    if (argc == 2 && equal(argv[1], "read")) {
        output("linux: read ready\n");
        char byte;
        long n = call(0, 0, (u64)&byte, 1);
        call(60, n == 1 ? 0 : 97, 0, 0);
        for (;;) {}
    }
    if (argc == 2 && equal(argv[1], "spin")) {
        output("linux: spinning\n");
        for (;;) __asm__ volatile("pause");
    }
    if (argc != 3 || !equal(argv[1], "argument with spaces") || !equal(argv[2], "")) {
        call(60, 91, 0, 0);
        for (;;) {}
    }
    output("linux: argv OK\n");
    if ((u64)stack % 16 != 0 || bss[0] != 0 || bss[31] != 0) {
        call(60, 99, 0, 0);
        for (;;) {}
    }
    bss[0] = 1;
    int found = 0, host = 0;
    for (; *env; ++env) {
        if (equal(*env, "LINUX_PROBE=local-only")) found = 1;
        if (equal(*env, "LINUX_HOST=1")) host = 1;
    }
    u64 *aux = (u64 *)(env + 1);
    int pagesz = 0, execfn = 0;
    for (unsigned i = 0; i < 32 && aux[0]; ++i, aux += 2) {
        if (aux[0] == 6 && aux[1] == 4096) pagesz = 1;
        if (aux[0] == 31 && equal((const char *)aux[1], argv[0])) execfn = 1;
    }
    if (!pagesz || !execfn) {
        call(60, 101, 0, 0);
        for (;;) {}
    }
    output("linux: stack/auxv/BSS OK\n");
    if (!found) {
        call(60, 92, 0, 0);
        for (;;) {}
    }
    output("linux: env OK\n");
    if (!host && (call(4, 0, 0, 0) != -38 || call(999, 0, 0, 0) != -38 ||
        call(9, 0, 0, 0) != -38)) {
        call(60, 93, 0, 0);
        for (;;) {}
    }
    output(host ? "host: real Linux execution\n" : "linux: ENOSYS/native collision OK\n");
    if (!host) {
        long legacy;
        __asm__ volatile("int $0x80" : "=a"(legacy) : "a"(3) : "memory");
        if (legacy != -38) {
            call(60, 100, 0, 0);
            for (;;) {}
        }
        output("linux: int80 rejected OK\n");
    }
    if (!host && (call(1, 1, (u64)-8, 32) != -14 || call(0, 0, 1, 1) != -14 ||
        call(2, 1, 0, 0) != -14 || call(3, 999, 0, 0) != -9 ||
        call(1, 1, 0, 0) != 0 || call(1, 1, 0x6ffeffff, 32) != -14 ||
        call(1, 0x100000001UL, 0, 0) != 0 ||
        call(1, 1, (u64)"range", (u64)-1) != -14 ||
        call(2, (u64)"/etc", 0, 0) != -38)) {
        call(60, 94, 0, 0);
        for (;;) {}
    }
    if (!host) output("linux: EFAULT/EBADF/zero count OK\n");
    long fd = call(2, (u64)(host ? "/etc/hostname" : "/etc/motd"), 0, 0);
    if (fd < 0) {
        call(60, 95, 0, 0);
        for (;;) {}
    }
    if (!host && call(0, fd, (u64)"readonly", 1) != -14) {
        call(60, 98, 0, 0);
        for (;;) {}
    }
    char bytes[256];
    long n;
    while ((n = call(0, fd, (u64)bytes, sizeof(bytes))) > 0) {
        if (call(1, 1, (u64)bytes, n) != n) break;
    }
    if (n != 0 || call(3, fd, 0, 0) != 0 || call(39, 0, 0, 0) <= 0) {
        call(60, 96, 0, 0);
        for (;;) {}
    }
    output("linux: files OK\n");
    call(231, 37, 0, 0);
    for (;;) {}
}
__asm__(".global _start\n"
        "_start:\n"
        "xor %ebp,%ebp\n"
        "mov %rsp,%rdi\n"
        "and $-16,%rsp\n"
        "call linux_main\n");
