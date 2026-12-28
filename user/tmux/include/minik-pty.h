/* SPDX-License-Identifier: MIT */
#ifndef MINIK_TMUX_PTY_H
#define MINIK_TMUX_PTY_H
#include <stdint.h>
#include <stddef.h>
#include <sys/types.h>
struct minik_pty_pair { uint64_t master, slave, token; };
struct minik_tty_mode { uint64_t flags, min, time; };
struct minik_poll_fd { int64_t fd; uint64_t events, revents; };
struct minik_session_info { uint64_t pid, parent, session, group, tty; };
struct minik_pty_spawn {
    uint64_t program, program_len, command, command_len, argv, environment;
    uint64_t cwd, cwd_len, slave;
};
struct minik_local_peer { uint64_t pid; uint32_t uid, gid; };
struct minik_local_message { uint64_t buffer, length, rights[4], count; };
struct minik_arg_vector { uint64_t count, used; unsigned char bytes[512]; };
struct minik_env_vector { uint64_t count, used; unsigned char bytes[1280]; };
struct minik_env_vector_ext { uint64_t count, used; unsigned char bytes[3072]; };
int minik_pty_open(struct minik_pty_pair *);
int minik_fd_nonblock(int, int);
int minik_fd_is_nonblock(int);
int minik_local_pair(int [2]);
int minik_local_listen(const char *, int);
int minik_local_connect(const char *);
int minik_local_accept(int);
int minik_local_peer(int, struct minik_local_peer *);
ssize_t minik_local_send(int, struct minik_local_message *);
ssize_t minik_local_recv(int, struct minik_local_message *);
pid_t minik_pty_spawn(const char *, char *const [], char *const [], const char *, int);
int minik_signal_dispatch(void);
#endif
