/* SPDX-License-Identifier: MIT */
#include "../../c/include/fcntl.h"
#undef O_CREAT
#undef O_EXCL
#undef O_TRUNC
#undef O_APPEND
#undef O_NONBLOCK
#undef O_CLOEXEC
#define O_CREAT 0x200
#define O_EXCL 0x800
#define O_TRUNC 0x400
#define O_APPEND 8
#define O_NONBLOCK 4
#define O_CLOEXEC 0x01000000
