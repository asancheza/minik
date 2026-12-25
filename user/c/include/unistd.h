/* SPDX-License-Identifier: MIT */
#ifndef MINIK_UNISTD_H
#define MINIK_UNISTD_H
#include <sys/types.h>
#include <getopt.h>
#define STDIN_FILENO 0
#define STDOUT_FILENO 1
#define STDERR_FILENO 2
#define SEEK_SET 0
#define SEEK_CUR 1
#define SEEK_END 2
ssize_t read(int fd, void *buffer, size_t size);
ssize_t write(int fd, const void *buffer, size_t size);
int close(int fd);
int dup2(int from, int to);
int pipe(int fds[2]);
off_t lseek(int fd, off_t offset, int whence);
int chdir(const char *path);
char *getcwd(char *buffer, size_t size);
int unlink(const char *path);
int rmdir(const char *path);
int isatty(int fd);
extern char **environ;
int getentropy(void *, size_t);
int access(const char *, int);
int ftruncate(int, off_t);
int fsync(int);
pid_t getpid(void);
#define F_OK 0
#define X_OK 1
#define W_OK 2
#define R_OK 4
_Noreturn void _exit(int status);
pid_t fork(void);
int execve(const char *path, char *const argv[], char *const envp[]);
#endif
