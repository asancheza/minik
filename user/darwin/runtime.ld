ENTRY(_minik_start)
PHDRS {
    text PT_LOAD FLAGS(5);
    data PT_LOAD FLAGS(6);
}
SECTIONS {
    . = 0x01000000;
    .text : { *(.text .text.*) *(.rodata .rodata.*) } :text
    ASSERT(. <= 0x01010000, "Darwin runtime text exceeds reserved range")
    . = 0x01010000;
    .data : {
        *(.data .data.*)
        *(.bss .bss.*)
        *(COMMON)
        BYTE(0)
    } :data
    ASSERT(. <= 0x01014000, "Darwin runtime data exceeds four pages")
    /DISCARD/ : { *(.comment) *(.note*) *(.eh_frame*) }
}
