/* SPDX-License-Identifier: MIT */
/* Private guest: drive a real tmux client through a native PTY. */
#include <errno.h>
#include <minik.h>
#include <minik-pty.h>
#include <poll.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/wait.h>
#include <unistd.h>

int main(void)
{
    struct minik_pty_pair pair;
    struct winsize size = {.ws_row = 24, .ws_col = 80};
    char *argv[] = {"/data/tmux", "-S", "/data/tmux.sock",
                    "attach-session", "-t", "demo", NULL};
    char *environment[] = {"TERM=xterm", "TERMINFO=/data/terminfo",
                           "PATH=/bin", "SHELL=/bin/sh", NULL};
    unsigned char *data = calloc(65537, 1);
    size_t used = 0;
    pid_t child = -1;
    int result = 1, detached = 0, reaped = 0;
    if (!data) { perror("attach: allocation"); return 1; }
    if (minik_pty_open(&pair) < 0) {
        perror("attach: PTY open");
        free(data);
        return 1;
    }
    if (ioctl(pair.slave, TIOCSWINSZ, &size) < 0 ||
        minik_fd_nonblock(pair.master, 1) < 0) {
        perror("attach: PTY setup");
        goto done;
    }
    child = minik_pty_spawn("/data/tmux", argv, environment, "/data", pair.slave);
    if (child < 0) { perror("attach: spawn"); goto done; }
    if (close(pair.slave) < 0) { perror("attach: close slave"); goto done; }
    pair.slave = UINT64_MAX;
    for (unsigned attempt = 0; attempt < 300; ++attempt) {
        struct pollfd ready = {.fd = pair.master, .events = POLLIN};
        if (poll(&ready, 1, 100) < 0) {
            if (errno == EINTR) continue;
            perror("attach: poll");
            goto done;
        }
        if (ready.revents & (POLLERR | POLLNVAL)) {
            fprintf(stderr, "attach: invalid PTY readiness (%d)\n", ready.revents);
            goto done;
        }
        if (ready.revents & POLLIN) {
            if (used == 65536) {
                fputs("attach: terminal output exceeded bounded buffer\n", stderr);
                goto done;
            }
            ssize_t count = read(pair.master, data + used, 65536 - used);
            if (count < 0) {
                if (errno == EAGAIN || errno == EINTR) continue;
                perror("attach: read");
                goto done;
            }
            used += count;
            data[used] = 0;
        }
        int status;
        pid_t waited = waitpid(child, &status, WNOHANG);
        if (waited < 0) { perror("attach: wait"); goto done; }
        if (waited == child) {
            reaped = 1;
            if (!detached || status != 0) {
                fprintf(stderr, "attach: client exited before successful detach (status=%d, keys-sent=%d)\n",
                        status, detached);
                goto done;
            }
            for (unsigned drain = 0; drain < 100 && used < 65536; ++drain) {
                ssize_t count = read(pair.master, data + used, 65536 - used);
                if (count > 0) {
                    used += count;
                    data[used] = 0;
                } else if (!count || (count < 0 && errno == EAGAIN)) {
                    break;
                } else if (count < 0 && errno != EINTR) {
                    perror("attach: drain");
                    goto done;
                }
            }
            if (used == 65536 ||
                !strstr((char *)data, "[detached (from session demo)]")) {
                fputs("attach: missing bounded client detach acknowledgement\n", stderr);
                goto done;
            }
            FILE *output = fopen("/data/attach-output.bin", "wb");
            if (!output) { perror("attach: output"); goto done; }
            int written = fwrite(data, 1, used, output) == used;
            int closed = fclose(output);
            if (!written || closed) { perror("attach: save output"); goto done; }
            puts("NATIVE_ATTACH both-pane-output/key-detach/client-status-0");
            result = 0;
            goto done;
        }
        if (!detached && strstr((char *)data, "genuine-pane-one") &&
            strstr((char *)data, "genuine-pane-two")) {
            const unsigned char keys[] = {2, 'd'};
            size_t sent = 0;
            for (unsigned retry = 0; sent != sizeof keys && retry < 100; ++retry) {
                ssize_t count = write(pair.master, keys + sent, sizeof keys - sent);
                if (count > 0) sent += count;
                else if (count < 0 && (errno == EAGAIN || errno == EINTR)) {
                    struct pollfd writable = {.fd = pair.master, .events = POLLOUT};
                    if (poll(&writable, 1, 100) < 0 && errno != EINTR) break;
                } else break;
            }
            if (sent != sizeof keys) { fputs("attach: detach keys were not written\n", stderr); goto done; }
            detached = 1;
        }
        if (minik_sleep_ms(10) < 0) { perror("attach: sleep"); goto done; }
    }
    fputs("attach: client did not render both panes and detach within bound\n", stderr);
done:
    if (result && used) {
        fputs("attach: observed native client bytes:\n", stderr);
        fwrite(data, 1, used, stderr);
        fputc('\n', stderr);
    }
    if (child > 0 && !reaped) {
        if (kill(child, SIGKILL) < 0) perror("attach: cancel client");
        else if (waitpid(child, NULL, 0) < 0) perror("attach: reap cancelled client");
    }
    if (pair.slave != UINT64_MAX && close(pair.slave) < 0) {
        perror("attach: close slave");
        result = 1;
    }
    if (close(pair.master) < 0) { perror("attach: close master"); result = 1; }
    free(data);
    return result;
}
