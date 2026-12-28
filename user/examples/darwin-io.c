#include <minik.h>
#include <stdio.h>
#include <sys/wait.h>
#include <unistd.h>

int main(void) {
    int fds[2];
    if (pipe(fds) != 0 || close(fds[0]) != 0) return 2;
    int stdio[3] = {0, fds[1], 2};
    pid_t pid = minik_spawn_io("/data/mac-echo closed-reader", stdio);
    if (close(fds[1]) != 0 || pid < 0) return 3;
    int status;
    if (waitpid(pid, &status, 0) != pid
        || !WIFEXITED(status) || WEXITSTATUS(status) != 1) return 4;
    puts("Darwin original: broken pipe propagated");
    return 0;
}
