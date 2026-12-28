.section .text
.global _minik_start
_minik_start:
    push %r8
    push %rcx
    push %rdx
    push %rsi
    push %rdi
    sub $8, %rsp
    call minik_darwin_init
    add $8, %rsp
    pop %rdi
    pop %rsi
    pop %rdx
    pop %rcx
    pop %r8
    call *%r8
    mov %eax, %edi
    call exit
    ud2

.global darwin_chkstk
darwin_chkstk:
    push %rcx
    push %rdx
    lea 24(%rsp), %rcx
    mov %rax, %rdx
1:
    cmp $4096, %rdx
    jb 2f
    sub $4096, %rcx
    testb $0, (%rcx)
    sub $4096, %rdx
    jmp 1b
2:
    sub %rdx, %rcx
    testb $0, (%rcx)
    pop %rdx
    pop %rcx
    ret
.section .note.GNU-stack,"",@progbits
