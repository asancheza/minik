#ifndef MINIK_TMUX_SYS_WAIT_H
#define MINIK_TMUX_SYS_WAIT_H
#include_next <sys/wait.h>
#define WUNTRACED 2
#define WIFSIGNALED(s) (((s) & 127) != 0 && ((s) & 127) != 127)
#define WTERMSIG(s) ((s) & 127)
#define WIFSTOPPED(s) (((s) & 255) == 127)
#define WSTOPSIG(s) (((s) >> 8) & 255)
#endif
