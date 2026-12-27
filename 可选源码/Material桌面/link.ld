/* 基于用户源码/link_user.ld。Rust large 模型会产生 .lrodata、.ldata、
 * .lbss 等节，全部置于加载器的镜像边界内。panic=abort 不使用栈展开表，
 * 丢弃 .eh_frame 避免向加载器传递 R_X86_64_PC64 重定位。 */
OUTPUT_FORMAT(elf64-x86-64)
OUTPUT_ARCH(i386:x86-64)

SECTIONS
{
    /* 【2026-11-05 动态地址】链接基址只作为重定位基准（各包统一 0x1000）。
       实际运行地址由内核在装载时向地址空间分配器申请镜像窗，段地址 = p_vaddr + lbase，
       由 elf_relocate 逐条修正 .rela。因此:
         · 不再需要"每个包一个基址"来避免父子包互相覆盖 —— 窗由分配器保证不相交；
         · 包可以被搬到任意对齐窗（含 0 附近的链接结果），不再声明"住在哪"。 */
    . = BASE;

    _user_start = .;

    .text : ALIGN(0x1000)
    {
        KEEP(*(.text.start))
        *(.text)
        *(.text.*)
        *(.ltext .ltext.*)
        *(.rodata)
        *(.rodata.*)
        *(.lrodata .lrodata.*)
    }

    _text_end = .;

    .data : ALIGN(0x1000)
    {
        *(.data)
        *(.data.*)
        *(.ldata .ldata.*)
        *(.ctors)
        *(.ctors.*)
        *(.dtors)
        *(.dtors.*)
    }

    _data_end = .;

    .bss : ALIGN(0x1000)
    {
        bss_start = .;
        _bss_start = .;
        __bss_start = .;
        *(.bss)
        *(.bss.*)
        *(.lbss .lbss.*)
        *(COMMON)

        /* 用户态运行栈 (16KB) */
        . = ALIGN(16);
        . += 0x4000;
        _user_stack_top = .;

        /* 一页 brk 堆空间(加载器从 PROG_HEAP_BASE 起分配) */
        . = ALIGN(0x1000);
        . += 0x1000;

        . = ALIGN(0x1000);
        bss_end = .;
        _bss_end = .;
    }

    _user_end = .;

    /DISCARD/ :
    {
        *(.eh_frame*)
        *(.comment)
        *(.comment.*)
        *(.debug_*)
        *(.zdebug_*)
        *(.note)
        *(.note.*)
        *(.gnu.*)
    }
}
