/* SPDX-License-Identifier: MIT */
/* Private guest probe: observe the inherited slave mode without changing it. */
#include <minik-pty.h>
#include <stdint.h>
#include <stdio.h>

extern long minik_c_syscall(unsigned long, unsigned long, unsigned long,
                           unsigned long, unsigned long);

int main(void)
{
    struct minik_tty_mode mode;
    long result = minik_c_syscall(275, 0, (uintptr_t)&mode, 0, 0);
    if (result < 0) {
        fprintf(stderr, "tmux-tty-probe: native TTY_GET failed (%ld)\n", result);
        return 1;
    }
    return printf("\r\nNATIVE_TTY flags=%lu min=%lu time=%lu\r\n",
                  (unsigned long)mode.flags, (unsigned long)mode.min,
                  (unsigned long)mode.time) < 0;
}
