.global _start
.section .text
_start:
    mov $1, %ebx
    mov %rsp, %r12
    test $15, %rsp
    jnz failure
    cmpq $4, (%rsp)
    jne failure
    mov 16(%rsp), %rax
    cmpl $0x00622061, (%rax)
    jne failure
    mov 24(%rsp), %rax
    cmpb $0, (%rax)
    jne failure
    mov 32(%rsp), %rax
    cmpl $0x6c696174, (%rax)
    jne failure
    cmpb $0, 4(%rax)
    jne failure
    cmpq $0, 40(%rsp)
    jne failure
    lea 48(%rsp), %r14
    mov $2, %ebx
    xor %r15d, %r15d
environment:
    mov (%r14), %rdi
    test %rdi, %rdi
    jz environment_end
    lea expected_environment(%rip), %rsi
    mov $17, %ecx
    repe cmpsb
    jne next_environment
    inc %r15d
next_environment:
    add $8, %r14
    jmp environment
environment_end:
    cmp $1, %r15d
    jne failure
    add $8, %r14
    xor %r15d, %r15d
    mov $3, %ebx
auxiliary:
    mov (%r14), %rax
    mov 8(%r14), %rbp
    add $16, %r14
    test %rax, %rax
    jz auxiliary_end
    cmp $3, %rax
    jne phent
    test %rbp, %rbp
    jz failure
    cmpl $1, (%rbp)
    jne failure
    or $1, %r15d
phent:
    cmp $4, %rax
    jne phnum
    cmp $56, %rbp
    jne failure
    or $2, %r15d
phnum:
    cmp $5, %rax
    jne pagesz
    cmp $1, %rbp
    jb failure
    cmp $16, %rbp
    ja failure
    or $4, %r15d
pagesz:
    cmp $6, %rax
    jne entry
    cmp $4096, %rbp
    jne failure
    or $8, %r15d
entry:
    cmp $9, %rax
    jne uid
    lea _start(%rip), %rdx
    cmp %rdx, %rbp
    jne failure
    or $16, %r15d
uid:
    cmp $11, %rax
    jne random
    mov $102, %eax
    syscall
    cmp %rax, %rbp
    jne failure
    or $32, %r15d
    jmp auxiliary
random:
    cmp $25, %rax
    jne execfn
    mov (%rbp), %rdx
    or 8(%rbp), %rdx
    jz failure
    or $64, %r15d
execfn:
    cmp $31, %rax
    jne auxiliary
    mov 8(%r12), %rsi
    mov %rbp, %rdi
compare_execfn:
    movb (%rsi), %dl
    cmpb %dl, (%rdi)
    jne failure
    inc %rdi
    inc %rsi
    test %dl, %dl
    jnz compare_execfn
    or $128, %r15d
    jmp auxiliary
auxiliary_end:
    cmp $255, %r15d
    jne failure
    cmpq $0, buffer(%rip)
    jne failure
    cmpb $0, buffer+8191(%rip)
    jne failure
    movb $42, buffer+8191(%rip)
    mov $4, %ebx

    mov $39, %eax
    syscall
    test %rax, %rax
    jle failure
    mov %rax, %r13
    mov $186, %eax
    syscall
    cmp %r13, %rax
    jne failure
    mov $110, %eax
    syscall
    test %rax, %rax
    jle failure
    mov $102, %eax
    syscall
    mov %rax, %r13
    mov $107, %eax
    syscall
    cmp %r13, %rax
    jne failure
    mov $104, %eax
    syscall
    mov %rax, %r13
    mov $108, %eax
    syscall
    cmp %r13, %rax
    jne failure

    mov $5, %ebx
    mov $0x7fffffff, %eax
    syscall
    cmp $-38, %rax
    jne failure
    mov $1, %eax
    mov $1, %edi
    xor %esi, %esi
    mov $1, %edx
    syscall
    cmp $-14, %rax
    jne failure
    mov $0, %eax
    xor %edi, %edi
    lea _start(%rip), %rsi
    mov $1, %edx
    syscall
    cmp $-14, %rax
    jne failure
    mov $3, %eax
    mov $-1, %edi
    syscall
    cmp $-9, %rax
    jne failure

    mov $6, %ebx
    mov $0x1234, %r10
    mov $0x5678, %r8
    mov $0x9abc, %r9
    mov $1, %eax
    mov $1, %edi
    xor %esi, %esi
    xor %edx, %edx
    syscall
    test %rax, %rax
    jnz failure
    cmp $0x1234, %r10
    jne failure
    cmp $0x5678, %r8
    jne failure
    cmp $0x9abc, %r9
    jne failure
    mov $8, %ebx
    mov $1, %eax
    mov $-1, %rsi
    syscall
    cmp $-14, %rax
    jne failure
    mov $9, %ebx
    mov $1, %eax
    lea buffer(%rip), %rsi
    mov $-1, %rdx
    syscall
    cmp $-14, %rax
    jne failure
    mov $1, %eax
    mov $-1, %edi
    xor %esi, %esi
    mov $1, %edx
    syscall
    cmp $-9, %rax
    jne failure

    mov $7, %ebx
    mov $63, %eax
    xor %edi, %edi
    syscall
    cmp $-14, %rax
    jne failure
    mov $63, %eax
    lea buffer(%rip), %rdi
    syscall
    test %rax, %rax
    jnz failure
    lea buffer+260(%rip), %rdi
    lea machine(%rip), %rsi
    mov $7, %ecx
    repe cmpsb
    jne failure
    cmpb $42, buffer+8191(%rip)
    jne failure
    mov $3, %eax
    mov $2, %edi
    syscall
    test %rax, %rax
    jnz failure

    mov $1, %eax
    mov $1, %edi
    lea success(%rip), %rsi
    mov $success_end-success, %edx
    syscall
    cmp $success_end-success, %rax
    jne failure
    mov $231, %eax
    xor %edi, %edi
    syscall
    ud2
failure:
    mov $1, %eax
    mov $1, %edi
    lea failed(%rip), %rsi
    mov $failed_end-failed, %edx
    syscall
    mov $231, %eax
    mov %ebx, %edi
    syscall
    ud2
.section .rodata
expected_environment:
    .asciz "MINIK_LINUX=works"
machine:
    .asciz "x86_64"
success:
    .ascii "Linux ABI: stack, auxv, identity, errno and BSS OK\n"
success_end:
failed:
    .ascii "Linux ABI: FAILED\n"
failed_end:
.section .bss
    .balign 4096
buffer:
    .skip 8192
.section .note.GNU-stack,"",@progbits
