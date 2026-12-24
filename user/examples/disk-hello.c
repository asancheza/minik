/* Freestanding Minik ABI demo, not a Linux binary or a libc implementation. */
typedef unsigned long u64;

static long call(u64 number, u64 a, u64 b, u64 c) {
    register u64 result __asm__("rax") = number;
    __asm__ volatile("int $0x80"
                     : "+a"(result)
                     : "D"(a), "S"(b), "d"(c)
                     : "memory", "cc");
    return (long)result;
}

void _start(void) {
    static volatile u64 entered = 1;
#if defined(TEST_NX)
    static unsigned char payload[] = {0xc3};
    ((void (*)(void))payload)();
#elif defined(TEST_TEXT)
    *(volatile unsigned char *)_start = 0;
#endif
    static const char message[] = "disk-C: native static ELF\n";
    long written = call(28, 1, (u64)message, sizeof(message) - 1);
    call(3, written == sizeof(message) - 1 && entered == 1 ? 0 : 1, 0, 0);
    for (;;) {
        __asm__ volatile("pause");
    }
}
