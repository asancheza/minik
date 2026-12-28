/* SPDX-License-Identifier: MIT */
#include <minik.h>
#include <math.h>
#include <stdio.h>
#include <string.h>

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
        char text[128];
        if (snprintf(text, sizeof text, "%+010.2f/%.*e/%g", -1.25, 2, 1000.0, 0.125) != 25 ||
            strcmp(text, "-000001.25/1.00e+03/0.125") ||
            fabs(sin(1.0) - 0.8414709848078965) > 0x1p-52 ||
            fabs(cos(1e100) - 0.9247242387519338) > 0x1p-52 ||
            fabs(atan2(-1.0, -1.0) + 2.356194490192345) > 0x1p-51 ||
            !signbit(sin(-0.0))) {
            puts("C numeric FAILED: floating format/trig");
            return 1;
        }
    }
    if (printf("C numeric floats: %.2f %.2e %.3g\n", 1.25, 1000.0, 0.125) < 0 ||
        fprintf(stdout, "C numeric trig: %.6f %.6f\n", sin(1.0), cos(1.0)) < 0)
        return 1;
    puts("C numeric: compiled f64 SSE2 arithmetic/yield/sleep OK");
    return 0;
}
