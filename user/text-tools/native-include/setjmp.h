/* SPDX-License-Identifier: MIT */
#ifndef MINIK_TEXT_SETJMP_H
#define MINIK_TEXT_SETJMP_H
typedef unsigned long jmp_buf[8];
int setjmp(jmp_buf) __attribute__((returns_twice));
_Noreturn void longjmp(jmp_buf, int);
#endif
