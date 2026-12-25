/* SPDX-License-Identifier: MIT */
#include <errno.h>
#include <fcntl.h>
#include <minik.h>
#include <stdio.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <unistd.h>

#define CHECK(test) do { if (!(test)) { \
    puts("C check FAILED: " #test); perror("check"); return 1; \
} } while (0)

int main(int argc, char **argv) {
    char cwd[MINIK_PATH_MAX + 1];
    CHECK(argc >= 2 && argv[argc] == NULL);
    if (!strcmp(argv[1], "child")) {
        CHECK(argc == 3 && !strcmp(argv[2], "literal"));
        CHECK(getcwd(cwd, sizeof(cwd)) && !strcmp(cwd, "/data/c-work"));
        return 37;
    }
    if (!strcmp(argv[1], "spin")) {
        for (;;) { CHECK(minik_yield() == 0); }
    }
    if (!strcmp(argv[1], "args")) {
        CHECK(argc == 4 && !strcmp(argv[2], "'a") && !strcmp(argv[3], "b'"));
        CHECK(puts("C args: quotes remain literal") == 0);
        return 0;
    }
    CHECK(argc == 2 && !strcmp(argv[1], "test"));
    CHECK(mkdir("/data/c-work", 0755u) == 0);
    CHECK(chdir("/data/c-work") == 0);
    CHECK(getcwd(cwd, sizeof(cwd)) && !strcmp(cwd, "/data/c-work"));
    CHECK(getcwd(cwd, 2) == NULL && errno == ERANGE);
    CHECK(getcwd(NULL, 128) == NULL && errno == EFAULT);
    CHECK(open("missing", O_RDONLY) == -1 && errno == ENOENT);
    CHECK(open("no-create", O_WRONLY | O_CREAT | O_EXCL, 0644u) == -1 && errno == ENOTSUP);
    CHECK(open("no-create", O_WRONLY | O_CREAT, 0600u) == -1 && errno == ENOTSUP);
    CHECK(open("no-create", O_RDONLY | O_TRUNC) == -1 && errno == EINVAL);
    CHECK(open("no-create", O_RDONLY | O_NONBLOCK) == -1 && errno == ENOTSUP);
    CHECK(close(-1) == -1 && errno == EBADF);
    CHECK(read(-1, cwd, 1) == -1 && errno == EBADF);
    CHECK(write(1, NULL, 1) == -1 && errno == EFAULT);
    CHECK(fork() == -1 && errno == ENOSYS);
    CHECK(execve("echo", NULL, NULL) == -1 && errno == ENOSYS);
    char overlong[MINIK_PATH_MAX + 2];
    memset(overlong, 'x', sizeof(overlong) - 1); overlong[sizeof(overlong) - 1] = 0;
    CHECK(open(overlong, O_RDONLY) == -1 && errno == ENAMETOOLONG);
    CHECK(mkdir("no-dir", 0700u) == -1 && errno == ENOTSUP);
    int fd = open("old", O_RDWR | O_CREAT | O_TRUNC, 0644u);
    CHECK(fd >= 3);
    CHECK(isatty(fd) == 0 && errno == ENOTTY);
    CHECK(isatty(-1) == 0 && errno == EBADF);
    CHECK(isatty(1) == 1);
    CHECK(write(fd, "abc", 3) == 3);
    CHECK(lseek(fd, -1, SEEK_SET) == -1 && errno == EINVAL);
    CHECK(lseek(fd, -1, SEEK_END) == 2);
    char bytes[8] = {0};
    CHECK(read(fd, bytes, sizeof(bytes)) == 1 && bytes[0] == 'c');
    CHECK(lseek(fd, 0, SEEK_SET) == 0);
    int alias = dup2(fd, 15);
    CHECK(alias == 15 && read(alias, bytes, 1) == 1 && bytes[0] == 'a');
    CHECK(lseek(fd, 0, SEEK_CUR) == 1);
    CHECK(close(alias) == 0);
    struct stat info;
    CHECK(fstat(fd, &info) == 0 && info.st_size == 3 && S_ISREG(info.st_mode));
    CHECK(rename("old", "new") == 0);
    CHECK(stat("old", &info) == -1 && errno == ENOENT);
    CHECK(unlink("new") == 0);
    CHECK(lseek(fd, 0, SEEK_SET) == 0);
    CHECK(read(fd, bytes, sizeof(bytes)) == 3 && !memcmp(bytes, "abc", 3));
    CHECK(close(fd) == 0);
    fd = open("append", O_WRONLY | O_CREAT, 0644u);
    CHECK(fd >= 3 && write(fd, "a", 1) == 1 && close(fd) == 0);
    fd = open("append", O_WRONLY | O_APPEND);
    CHECK(fd >= 3 && lseek(fd, 0, SEEK_SET) == 0 && write(fd, "b", 1) == 1);
    CHECK(close(fd) == 0);
    fd = open("append", O_RDONLY);
    CHECK(fd >= 3 && read(fd, bytes, sizeof(bytes)) == 2 && !memcmp(bytes, "ab", 2));
    CHECK(close(fd) == 0);
    CHECK(unlink("/data/c-work") == -1 && errno == EISDIR);
    CHECK(rmdir("/data/c-work") == -1 && errno == ENOTEMPTY);
    CHECK(rmdir("append") == -1 && errno == ENOTDIR);
    CHECK(rename("append", "/tmp/c-cross") == -1 && errno == EXDEV);
    CHECK(chmod("append", 0600u) == 0 && stat("append", &info) == 0);
    CHECK((info.st_mode & 0777u) == 0600u);
    CHECK(unlink("append") == 0);
    int descriptors[16], count = 0;
    while (count < 16) {
        int next = open("/etc/motd", O_RDONLY);
        if (next < 0) break;
        descriptors[count++] = next;
    }
    CHECK(count == 13 && errno == EMFILE);
    while (count) CHECK(close(descriptors[--count]) == 0);
    int pair[2];
    CHECK(pipe(pair) == 0);
    CHECK(write(pair[1], "pipe", 4) == 4);
    CHECK(close(pair[1]) == 0);
    CHECK(read(pair[0], bytes, sizeof(bytes)) == 4 && !memcmp(bytes, "pipe", 4));
    CHECK(read(pair[0], bytes, sizeof(bytes)) == 0 && close(pair[0]) == 0);
    CHECK(pipe(pair) == 0 && close(pair[0]) == 0);
    CHECK(write(pair[1], "x", 1) == -1 && errno == EPIPE);
    CHECK(close(pair[1]) == 0);
    pid_t child = minik_spawn("/data/c-check child literal");
    int status = -1;
    CHECK(child > 0 && waitpid(child, &status, 0) == child);
    CHECK(WIFEXITED(status) && WEXITSTATUS(status) == 37);
    CHECK(waitpid(child, &status, 0) == -1 && errno == ECHILD);
    CHECK(waitpid(-1, &status, 0) == -1 && errno == ENOTSUP);
    CHECK(waitpid(1, &status, 2) == -1 && errno == ENOTSUP);
    CHECK(minik_spawn("/data/absent") == -1 && errno == ENOENT);
    child = minik_spawn("/data/c-check spin");
    CHECK(child > 0 && waitpid(child, &status, WNOHANG) == 0);
    CHECK(minik_cancel(child) == 0);
    CHECK(waitpid(child, &status, 0) == child && WEXITSTATUS(status) == 137);
    CHECK(pipe(pair) == 0);
    int stdio[3] = {0, pair[1], 2};
    child = minik_spawn_io("echo inherited-pipe", stdio);
    CHECK(child > 0 && close(pair[1]) == 0);
    char message[64] = {0};
    CHECK(waitpid(child, NULL, 0) == child);
    CHECK(read(pair[0], message, sizeof(message)) == 15);
    CHECK(!memcmp(message, "inherited-pipe\n", 15) && close(pair[0]) == 0);
    char moving[] = "abcdef";
    memmove(moving + 1, moving, 5);
    CHECK(!memcmp(moving, "aabcde", 6));
    memmove(moving, moving + 1, 5);
    CHECK(!memcmp(moving, "abcde", 5));
    CHECK(chdir("/data") == 0 && rmdir("c-work") == 0);
    CHECK(puts("C check: files/cwd/rename/unlink/pipe/wait/errors OK") == 0);
    return 0;
}
