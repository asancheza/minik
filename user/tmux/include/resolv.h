#ifndef MINIK_TMUX_RESOLV_H
#define MINIK_TMUX_RESOLV_H
#include <stddef.h>
int b64_ntop(const char *, size_t, char *, size_t);
int b64_pton(const char *, unsigned char *, size_t);
#endif
