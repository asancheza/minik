/* SPDX-License-Identifier: MIT */
#include <minik.h>
#include <stdio.h>

static long sleep_ms(unsigned long ms) {
    long result;
    __asm__ volatile("int $0x80" : "=a"(result)
        : "a"(48ul), "D"(ms), "S"(0ul), "d"(0ul) : "memory");
    return result;
}

int main(void) {
    volatile double left = 1.5, right = 2.25;
    double sum = left + right;
    double product = left * right;
    for (unsigned int i = 0; i < 64; ++i) {
        if (minik_yield() != 0 || sleep_ms(2) != 0) {
            puts("C numeric FAILED: scheduling");
            return 1;
        }
        if (left + right != sum || left * right != product ||
            sum != 3.75 || product != 3.375 || right / left != 1.5) {
            puts("C numeric FAILED: f64 arithmetic");
            return 1;
        }
    }
    puts("C numeric: compiled f64 SSE2 arithmetic/yield/sleep OK");
    return 0;
}
