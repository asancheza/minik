/* SPDX-License-Identifier: MIT */
#include <errno.h>
#include <fcntl.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/random.h>
#include <sys/stat.h>
#include <sys/time.h>
#include <unistd.h>

#define CHECK(value) do { if (!(value)) { \
    fprintf(stderr, "Darwin ABI probe line %d errno %d\n", __LINE__, errno); return 1; \
} } while (0)

static long raw(unsigned number, long a, long b, long c) {
    long result = 0x02000000L + number;
    unsigned char failed;
    __asm__ volatile("syscall; setc %1" : "+a"(result), "=qm"(failed)
                     : "D"(a), "S"(b), "d"(c) : "rcx", "r11", "memory", "cc");
    return failed ? -result : result;
}

int main(int argc, char **argv) {
    if (argc > 1 && !strcmp(argv[1], "environment")) {
        const char *first = getenv("DARWIN_PORT_0");
        const char *last = getenv("DARWIN_PORT_9");
        CHECK(first && !strcmp(first, "value0"));
        CHECK(last && !strcmp(last, "value9"));
        puts("Darwin environment: extended vector OK");
        return 0;
    }
    if (argc > 1 && !strcmp(argv[1], "identity")) {
        char path[128];
        CHECK(getcwd(path, sizeof(path)));
        printf("Darwin identity: %u:%u cwd=%s\n", getuid(), getgid(), path);
        return 0;
    }
    if (argc > 1 && !strcmp(argv[1], "stack-fail")) {
        extern void __stack_chk_fail(void);
        __stack_chk_fail();
        return 1;
    }
    if (argc > 1 && (!strcmp(argv[1], "readonly") || !strcmp(argv[1], "unmapped"))) {
        volatile char *page = mmap(NULL, 4096, PROT_READ | PROT_WRITE,
                                   MAP_PRIVATE | MAP_ANON, -1, 0);
        CHECK(page != MAP_FAILED);
        *page = 1;
        if (!strcmp(argv[1], "readonly")) {
            CHECK(mprotect((void *)page, 4096, PROT_READ) == 0);
            *page = 2;
        } else {
            CHECK(munmap((void *)page, 4096) == 0);
            volatile char forbidden = *page;
            (void)forbidden;
        }
        fputs("Darwin ABI: forbidden memory access survived\n", stderr);
        return 1;
    }
    CHECK(raw(65535, 0, 0, 0) == -ENOSYS);
    CHECK(raw(326, 0, 0, 0) == -ENOSYS);
    long native = 234;
    unsigned char carry;
    __asm__ volatile("int $0x80; setc %1" : "+a"(native), "=qm"(carry)
                     : : "memory", "cc");
    CHECK(carry && native == ENOSYS);
    CHECK(getpid() > 0 && getuid() == geteuid() && getgid() == getegid());
    struct stat console_info;
    CHECK(fstat(STDOUT_FILENO, &console_info) == 0 && S_ISCHR(console_info.st_mode));
    CHECK(open((const char *)1, O_RDONLY) == -1 && errno == EFAULT);
    CHECK(read(-1, &native, 1) == -1 && errno == EBADF);
    CHECK(getentropy(NULL, 0) == 0);
    unsigned char entropy[256];
    CHECK(getentropy(entropy, sizeof(entropy)) == 0);
    CHECK(getentropy(entropy, 257) == -1 && errno == EIO);
    CHECK(getentropy((void *)1, 8) == -1 && errno == EFAULT);
    struct timeval time;
    CHECK(gettimeofday(&time, NULL) == 0 && time.tv_sec > 1700000000 && time.tv_usec == 0);
    char cwd[128], short_path[1];
    CHECK(getcwd(cwd, sizeof(cwd)));
    CHECK(!getcwd(short_path, sizeof(short_path)) && errno == ERANGE);
    char *allocated_cwd = getcwd(NULL, 0);
    CHECK(allocated_cwd && !strcmp(cwd, allocated_cwd)); free(allocated_cwd);
    char format[80];
    CHECK(snprintf(format, sizeof(format), "%s:%04d %.2f", "format", 7, 1.25) == 16);
    CHECK(!strcmp(format, "format:0007 1.25"));
    void *heap = malloc(513); CHECK(heap); memset(heap, 0x5a, 513);
    heap = realloc(heap, 1025); CHECK(heap && ((unsigned char *)heap)[512] == 0x5a); free(heap);
    char *mapped = mmap(NULL, 4097, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANON, -1, 0);
    CHECK(mapped != MAP_FAILED && mapped[0] == 0 && mapped[4096] == 0);
    mapped[0] = 3; mapped[4096] = 7;
    CHECK(mprotect(mapped, 4097, PROT_READ) == 0 && mapped[0] == 3 && mapped[4096] == 7);
    CHECK(munmap(mapped, 4097) == 0);
    CHECK(mmap(NULL, 4096, PROT_READ | PROT_WRITE | PROT_EXEC,
               MAP_PRIVATE | MAP_ANON, -1, 0) == MAP_FAILED && errno == EACCES);
    int pair[2]; CHECK(pipe(pair) == 0 && pair[0] != pair[1]);
    CHECK(fcntl(pair[0], F_GETFL) == O_RDONLY);
    CHECK(fcntl(pair[0], F_SETFL, O_NONBLOCK) == 0);
    char byte;
    CHECK(read(pair[0], &byte, 1) == -1 && errno == EAGAIN);
    CHECK(write(pair[1], "p", 1) == 1 && read(pair[0], &byte, 1) == 1 && byte == 'p');
    struct stat info;
    CHECK(fstat(pair[0], &info) == 0 && S_ISFIFO(info.st_mode));
    CHECK(close(pair[1]) == 0 && read(pair[0], &byte, 1) == 0 && close(pair[0]) == 0);
    FILE *file = fopen("/tmp/abi-file", "w+"); CHECK(file);
    CHECK(fwrite("abc\n", 1, 4, file) == 4 && fflush(file) == 0);
    CHECK(fseek(file, 0, SEEK_SET) == 0 && fgetc(file) == 'a');
    CHECK(fseek(file, 4, SEEK_SET) == 0 && fgetc(file) == EOF && feof(file));
    CHECK(file->_flags & 0x20);
    clearerr(file); CHECK(!feof(file) && !(file->_flags & 0x20));
    int copied = dup(fileno(file)); CHECK(copied >= 0);
    CHECK(fstat(copied, &info) == 0 && S_ISREG(info.st_mode) && info.st_size == 4);
    CHECK(ftruncate(copied, 2) == 0 && fsync(copied) == 0);
    CHECK(close(copied) == 0 && fclose(file) == 0);
    CHECK(stat("/tmp/abi-file", &info) == 0 && info.st_size == 2);
    CHECK(chmod("/tmp/abi-file", 0600) == 0);
    CHECK(stat("/tmp/abi-file", &info) == 0 && (info.st_mode & 0777) == 0600);
    CHECK(unlink("/tmp/abi-file") == 0);
    CHECK(stat("/tmp/abi-file", &info) == -1 && errno == ENOENT);
    puts("Darwin ABI: files/stat144, errno/carry, stdio/FILE152, heap, mmap, pipes, entropy and isolation OK");
    return 0;
}
