.section .text
.global _start
_start:
#ifdef MACHO_PROBE
    mov $0x0200ffff, %eax
    syscall
    jnc failed
    cmp $78, %eax
    jne failed
    mov $0x02000004, %eax
    mov $99, %edi
    lea message(%rip), %rsi
    mov $1, %edx
    syscall
    jnc failed
    cmp $9, %eax
    jne failed
    mov $0x02000004, %eax
    mov $1, %edi
    xor %esi, %esi
    mov $1, %edx
    syscall
    jnc failed
    cmp $14, %eax
    jne failed
    mov $0x500000, %eax
    cmpb $0, (%rax)
    jne failed
    movb $42, (%rax)
    cmpb $42, (%rax)
    jne failed
#endif
#ifdef MACHO_REPEAT
    mov $200, %r12d
repeat:
#endif
    lea message(%rip), %rsi
    mov $message_end-message, %edx
write:
    stc
    mov $0x02000004, %eax
    mov $1, %edi
    syscall
    jc failed
    test %rax, %rax
    jz failed
    cmp %rdx, %rax
    ja failed
    add %rax, %rsi
    sub %rax, %rdx
    jnz write
#ifdef MACHO_REPEAT
    dec %r12d
    jnz repeat
#endif
#ifdef MACHO_EXIT
    mov $MACHO_EXIT, %edi
#else
    xor %edi, %edi
#endif
    jmp exit
failed:
    mov $1, %edi
exit:
    mov $0x02000001, %eax
    syscall
    ud2
message:
#ifdef MACHO_PROBE
    .ascii "Mach-O: errors, carry and zero-fill OK\n"
#else
    .ascii "Mach-O: hello from Darwin syscalls on Minik\n"
#endif
message_end:
