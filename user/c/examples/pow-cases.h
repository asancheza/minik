/* SPDX-License-Identifier: MIT */
/* Expected binary64 values computed with 160-digit decimal arithmetic. */
static const struct { double x, y, expected; } pow_cases[] = {
    {0x1.2p3, 0x1p-1, 0x1.8p1},
    {0x1.1ffffffffffffp3, 0x1p-1, 0x1.7ffffffffffffp1},
    {0x1.2000000000001p3, 0x1p-1, 0x1.8000000000001p1},
    {0x1.2p3, 0x1.0000000000001p-1, 0x1.8000000000002p1},
    {0x1.0000000000001p0, 0x1.1c37937e08p53, 0x1.26c41b1a61c92p3},
    {0x1.fffffffffffffp-1, 0x1.1c37937e08p53, 0x1.5164a390287e9p-2},
    {0x1p1, -0x1.0c8p10, 0x0.0000000000001p-1022},
    {0x1p1, -0x1.ff8p9, 0x0.8p-1022},
    {0x0.0000000000001p-1022, 0x1p-1, 0x1p-537},
    {0x1.fffffffffffffp1023, 0x1p-1, 0x1.fffffffffffffp511},
    {0x1.4p3, 0x1.9p6, 0x1.249ad2594c37dp332},
    {0x1.4p3, -0x1.9p6, 0x1.bff2ee48e0530p-333}
};
