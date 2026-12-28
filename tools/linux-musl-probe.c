#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/syscall.h>
#include <unistd.h>

static _Thread_local volatile unsigned tls = 17;
#ifndef TLS_PADDING
#define TLS_PADDING 1
#endif
static _Thread_local volatile unsigned char tls_padding[TLS_PADDING];

int main(int argc, char **argv) {
    if (argc != 2 || (strcmp(argv[1], "musl-local") && strcmp(argv[1], "libc-only"))) {
        if (argc == 2 && !strcmp(argv[1], "identity")) {
            if (tls != 17) return 126;
            printf("musl: uid=%u gid=%u TLS=%u\n", getuid(), getgid(), tls);
            return 0;
        }
        if (argc == 2 && !strcmp(argv[1], "stream")) {
            char *data = malloc(12288);
            if (!data) return 118;
            memset(data, 'x', 12288);
            if (fwrite(data, 1, 12288, stdout) != 12288) return 119;
            free(data);
            return 0;
        }
        if (argc == 2 && !strcmp(argv[1], "bounds")) {
            if (syscall(SYS_arch_prctl, 0x1003, 1) != -1 || errno != EFAULT) return 120;
            if (syscall(SYS_arch_prctl, 0x1002, -1L) != -1 || errno != EPERM || tls != 17) return 121;
            if (syscall(SYS_writev, 1, 1, 1) != -1 || errno != EFAULT) return 122;
            if (syscall(SYS_clone, 0, 0, 0, 0, 0) != -1 || errno != ENOSYS) return 123;
            if (syscall(SYS_rt_sigaction, 0, 0, 0, 0) != -1 || errno != ENOSYS) return 124;
            if (mprotect((void *)0x4ffff000, 0, PROT_READ)) return 117;
            if (mprotect((void *)0x4ffff000, 0, 0x80)) return 127;
            if (mprotect((void *)0x4ffff000, 4096, 0x80) != -1 || errno != EINVAL) return 138;
            void *page = mmap(NULL, 4096, PROT_READ | PROT_WRITE,
                              MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
            if (page == MAP_FAILED) return 128;
            *(char *)page = 0x31;
            if (mmap(page, 513 * 4096, PROT_READ | PROT_WRITE,
                     MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED, -1, 0) != MAP_FAILED ||
                errno != ENOMEM || *(char *)page != 0x31) return 129;
            if (mmap(NULL, 513 * 4096, PROT_READ | PROT_WRITE,
                     MAP_PRIVATE | MAP_ANONYMOUS, -1, 0) != MAP_FAILED || errno != ENOMEM) return 130;
            if (munmap(page, 4096)) return 131;
            void *regions[32];
            for (unsigned index = 0; index < 32; ++index) {
                regions[index] = mmap(NULL, index ? 4096 : 3 * 4096, PROT_READ | PROT_WRITE,
                                      MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
                if (regions[index] == MAP_FAILED) return 132;
            }
            char *middle = (char *)regions[0] + 4096;
            *middle = 0x31;
            if (mprotect(middle, 4096, PROT_NONE) != -1 || errno != ENOMEM || *middle != 0x31) return 133;
            if (munmap(middle, 4096) != -1 || errno != ENOMEM || *middle != 0x31) return 134;
            if (mmap(middle, 4096, PROT_READ | PROT_WRITE,
                     MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED, -1, 0) != MAP_FAILED ||
                errno != ENOMEM || *middle != 0x31) return 135;
            for (unsigned index = 0; index < 32; ++index)
                if (munmap(regions[index], index ? 4096 : 3 * 4096)) return 136;
            if (syscall(SYS_set_tid_address, 1) <= 0) return 125;
            puts("musl: syscall bounds/no thread or signal stubs OK");
            return 37;
        }
        if (argc == 2 && !strcmp(argv[1], "oom")) {
            volatile unsigned char *data = mmap(NULL, 480 * 4096, PROT_READ | PROT_WRITE,
                                               MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
            if (data == MAP_FAILED) return 110;
            for (unsigned page = 0; page < 480; ++page) data[page * 4096] = 1;
            return 111;
        }
        if (argc == 2 && !strcmp(argv[1], "spin")) {
            tls = 83;
            puts("musl: TLS spin ready");
            for (;;) {
                tls_padding[0] = 71;
                if (tls != 83 || tls_padding[0] != 71) return 112;
                __asm__ volatile("pause" ::: "memory");
            }
        }
        if (argc == 2 && !strcmp(argv[1], "guard-fault")) {
            volatile unsigned char *data = mmap(NULL, 4096, PROT_READ | PROT_WRITE,
                                               MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
            if (data == MAP_FAILED) return 115;
            data[0] = 1;
            if (mprotect((void *)data, 4096, PROT_NONE)) return 116;
            return data[0];
        }
        return 91;
    }
    if (tls != 17) return 92;
    tls = 73;
    tls_padding[0] = 41;
    tls_padding[TLS_PADDING - 1] = 41;
    unsigned long fs;
    if (syscall(SYS_arch_prctl, 0x1003, &fs) || !fs) return 102;
    printf("musl: startup/argv/TLS=%u\n", tls);
    for (unsigned iteration = 0; iteration < 8; ++iteration) {
        size_t size = 65536 + iteration * 123;
        unsigned char *data = malloc(size);
        if (!data) return 93;
        memset(data, 0x5a, size);
        if (data[0] != 0x5a || data[size - 1] != 0x5a || tls != 73 ||
            tls_padding[0] != 41 || tls_padding[TLS_PADDING - 1] != 41) return 94;
        free(data);
    }
    puts("musl: malloc/free OK");
    if (!strcmp(argv[1], "libc-only")) return 37;
    void *page = mmap(NULL, 3 * 4096, PROT_READ | PROT_WRITE,
                      MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    if (page == MAP_FAILED) return 95;
    memset(page, 0x31, 3 * 4096);
    char *middle = (char *)page + 4096;
    if (mprotect(middle, 4096, PROT_READ) || *middle != 0x31) return 96;
    if (mprotect(middle, 4096, PROT_NONE)) return 97;
    if (syscall(SYS_write, 1, middle, 1) != -1 || errno != EFAULT) return 137;
    if (mprotect(middle, 4096, PROT_READ | PROT_WRITE) || *middle != 0x31) return 103;
    if (munmap(middle, 4096)) return 98;
    if (mmap(middle, 4096, PROT_READ | PROT_WRITE,
             MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED, -1, 0) != middle || *middle != 0) return 104;
    if (*(char *)page != 0x31 || *((char *)page + 8192) != 0x31) return 105;
    if (mprotect(page, 0, PROT_READ)) return 117;
    if (munmap(page, 3 * 4096)) return 106;
    errno = 0;
    if (mmap(NULL, 0, PROT_READ, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0) != MAP_FAILED || errno != EINVAL) return 107;
    if (mprotect((void *)0x4ffff000, 4096, PROT_READ) != -1 || errno != ENOMEM) return 108;
    unsigned long old = syscall(SYS_brk, 0);
    if (syscall(SYS_brk, old + 4096) != (long)(old + 4096)) return 113;
    *(volatile char *)old = 0x3a;
    if (syscall(SYS_brk, old) != (long)old || syscall(SYS_brk, -1L) != (long)old) return 114;
    puts("musl: mmap/mprotect/munmap OK");
    return 37;
}
