#ifndef MINIK_MODERN_SETJMP_H
#define MINIK_MODERN_SETJMP_H
/* Only library-internal unwinding; no libc ABI or saved signal mask. */
typedef void *jmp_buf[5];
#define setjmp(buffer) __builtin_setjmp(buffer)
#define longjmp(buffer, value) __builtin_longjmp(buffer, 1)
#endif
