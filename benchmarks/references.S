# SysV x86-64. Handwritten size references, no optimality claim.
.text
.globl REF_sum
.type REF_sum,@function
REF_sum:
    mov %rdx,%rax
    test %rsi,%rsi
    jz 2f
1:
    add -8(%rdi,%rsi,8),%rax
    dec %rsi
    jnz 1b
2:
    ret
.size REF_sum,.-REF_sum

.globl REF_distance
.type REF_distance,@function
REF_distance:
    mov %rdi,%rax
    sub %rsi,%rax
    jnc 3f
    neg %rax
3:
    ret
.size REF_distance,.-REF_distance
.section .note.GNU-stack,"",@progbits
