.global _start
.section .text
_start:
#ifdef LINUX_ISOLATION
    mov $14, %eax
    int $0x80
    cmp $-38, %rax
    jne failure
    mov $3, %eax
    int $0x80
    cmp $-38, %rax
    jne failure
    mov $0x02000004, %eax
    syscall
    cmp $-38, %rax
    jne failure
#endif
#ifdef LINUX_COPY
read_again:
    xor %eax, %eax
    xor %edi, %edi
#ifdef LINUX_WIDEFD
    mov $0x100000000, %rdi
#endif
    lea buffer(%rip), %rsi
    mov $4096, %edx
    syscall
    test %rax, %rax
    js failure
    jz done
    mov %rax, %rdx
    lea buffer(%rip), %rsi
write_again:
    mov $1, %eax
    mov $1, %edi
#ifdef LINUX_WIDEFD
    mov $0x100000001, %rdi
#endif
    syscall
    test %rax, %rax
    jle failure
    add %rax, %rsi
    sub %rax, %rdx
    jnz write_again
    jmp read_again
#else
    mov $1, %r12d
#ifdef LINUX_REPEAT
    mov $200, %r12d
#endif
again:
    lea message(%rip), %rsi
    mov $message_end-message, %edx
write_again:
    mov $1, %eax
    mov $1, %edi
    syscall
    test %rax, %rax
    jle failure
    add %rax, %rsi
    sub %rax, %rdx
    jnz write_again
    dec %r12d
    jnz again
#endif
done:
    mov $60, %eax
    xor %edi, %edi
#ifdef LINUX_SEVEN
    mov $7, %edi
#endif
    syscall
    ud2
failure:
    mov $60, %eax
    mov $1, %edi
    syscall
    ud2
.section .rodata
message:
    .ascii "Linux ELF: native syscall on MiniK\n"
message_end:
.section .bss
    .balign 4096
buffer:
    .skip 4096
.section .note.GNU-stack,"",@progbits
