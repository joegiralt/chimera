/* Copyright (C) 2026 Joe Giralt */
/* SPDX-License-Identifier: GPL-3.0-or-later */

/* The flasher alone in ITCM (ADR 0344): linked and run at 0x0400, copied
   there whole by the firmware. Nothing outside this region exists to it, so
   a reference into bank 1 or bank 2 fails this link. The plan sits at
   0xE000 and the stack ends ITCM (chimera_image::flasher). */
MEMORY
{
    ITCM (rwx) : ORIGIN = 0x00000400, LENGTH = 0xDC00
}

ENTRY(flasher_reset);

SECTIONS
{
    .vectors ORIGIN(ITCM) :
    {
        KEEP(*(.vectors));
        KEEP(*(.blob_header));
    } > ITCM

    .text : ALIGN(4) { *(.text .text.*); } > ITCM
    .rodata : ALIGN(4) { *(.rodata .rodata.*); } > ITCM
    .data : ALIGN(4) { *(.data .data.*); . = ALIGN(4); } > ITCM
    __eblob = .;

    .bss (NOLOAD) : ALIGN(4)
    {
        __sbss = .;
        *(.bss .bss.* COMMON);
        . = ALIGN(4);
        __ebss = .;
    } > ITCM

    /DISCARD/ : { *(.ARM.exidx .ARM.exidx.* .ARM.extab.*); }
}

ASSERT(ADDR(.vectors) == 0x400 && SIZEOF(.vectors) == 96, "flasher.x: 16 vectors, then the 32-byte header, at 0x400");
ASSERT(__eblob - 0x400 <= 12288, "flasher.x: the blob is over 12 KB (BLOB_MAX)");
ASSERT(__ebss <= 0xE000, "flasher.x: .bss runs into the plan");
