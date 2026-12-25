/* SPDX-License-Identifier: MIT */
.section .text
.global _start
.type _start, @function
_start:
    xor %ebp, %ebp
    cld
    and $-16, %rsp
    call minik_c_start
    ud2
.size _start, .-_start
.section .note.GNU-stack,"",@progbits
